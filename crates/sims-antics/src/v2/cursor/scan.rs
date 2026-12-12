//! Statement scans (deferred uses, raw code, helper calls) and mutable expression walks.

use super::*;

/// Whether `e` names `name` as an identifier.
pub(super) fn mentions_expr(e: &V2Expr, name: &str) -> bool {
    names_in_expr(e, name, mentions)
}

/// An `on_drop` closure in `list` (nested statements included) naming `name`: it runs as
/// its guard's scope ends, after the cursor may have moved.
pub(super) fn deferred_use(list: &[V2Stmt], name: &str) -> Option<Span> {
    let mut at = None;
    walk_stmts(list, &mut |s| {
        if let V2Stmt::Guard {
            span,
            init: crate::v2::ast::GuardInit::OnDrop { body },
            ..
        } = s
            && body.iter().any(|b| mentions(b, name))
        {
            at = at.or(Some(*span));
        }
    });
    at
}

/// A raw block in `list` (nested statements included) that defines a jump label.
pub(super) fn raw_label_in(list: &[V2Stmt]) -> Option<Span> {
    let mut at = None;
    walk_stmts(list, &mut |s| {
        if let V2Stmt::RawAir { code, span } = s
            && crate::v2::lower::raw_defines_label(code)
        {
            at = at.or(Some(*span));
        }
    });
    at
}

/// A raw block in `list` (nested statements included).
pub(super) fn raw_in(list: &[V2Stmt]) -> Option<Span> {
    let mut at = None;
    walk_stmts(list, &mut |s| {
        if let V2Stmt::RawAir { span, .. } = s {
            at = at.or(Some(*span));
        }
    });
    at
}

/// A call in `list` (nested statements included) of an inline helper that holds raw code
/// ([`MovingFns`]).
pub(super) fn calls_raw_helper(list: &[V2Stmt], fns: &MovingFns) -> Option<Span> {
    calls_helper_in(list, &fns.raw)
}

/// A call in `list` (nested statements included) of an inline helper named in `helpers`.
pub(super) fn calls_helper_in(list: &[V2Stmt], helpers: &BTreeSet<String>) -> Option<Span> {
    let mut at = None;
    walk_stmts(list, &mut |s| {
        for e in stmt_exprs(s) {
            walk_expr(e, &mut |x| {
                let name = match x {
                    V2Expr::Call { callee, .. } => match callee.as_ref() {
                        V2Expr::Ident(_, n) => Some(n),
                        _ => None,
                    },
                    V2Expr::MethodCall {
                        receiver, method, ..
                    } if matches!(receiver.as_ref(), V2Expr::Ident(_, r) if r == "self") => {
                        Some(method)
                    }
                    _ => None,
                };
                if name.is_some_and(|n| helpers.contains(n)) {
                    at = at.or(Some(x.span()));
                }
            });
        }
    });
    at
}

/// A raw block in `list` (nested statements included) naming `name`.
pub(super) fn raw_names(list: &[V2Stmt], name: &str) -> Option<Span> {
    let mut at = None;
    walk_stmts(list, &mut |s| {
        if let V2Stmt::RawAir { code, span } = s
            && raw_word(code, name)
        {
            at = at.or(Some(*span));
        }
    });
    at
}

/// Whether evaluating `e` may move the cursor (as [`moves_cursor`] counts).
pub fn moves_cursor_expr(e: &V2Expr, moving_fns: &MovingFns) -> bool {
    let mut found = false;
    walk_expr(e, &mut |x| {
        found |= matches!(x, V2Expr::MutRef { inner, .. } if moving_fns.writes_handle(inner))
            || crate::v2::lower::node_moves_cursor_implicitly(x)
            || is_on_step(x, moving_fns)
            || calls_one_of(x, moving_fns)
            || moving_fns.passes_target(x);
    });
    found
}

pub(super) fn stmt_span(s: &V2Stmt) -> Span {
    crate::v2::specialize::stmt_span(s)
}

/// The expressions a statement holds directly, mutably.
pub(crate) fn stmt_exprs_mut(s: &mut V2Stmt) -> Vec<&mut V2Expr> {
    match s {
        V2Stmt::Let { init, .. }
        | V2Stmt::LetSome { init, .. }
        | V2Stmt::IfLetSome { init, .. } => vec![init],
        V2Stmt::Assign { target, value, .. } => vec![target, value],
        V2Stmt::Guard { init, .. } => init.exprs_mut(),
        V2Stmt::While { cond, .. } | V2Stmt::If { cond, .. } => vec![cond],
        V2Stmt::ForEach { iter, .. } => iter.exprs_mut(),
        V2Stmt::Match { scrutinee, .. } => vec![scrutinee],
        V2Stmt::Return { value: Some(v), .. } => vec![v],
        V2Stmt::Expr { expr, .. } => vec![expr],
        _ => Vec::new(),
    }
}

impl Strip<'_> {
    pub(super) fn block(&self, list: &mut [V2Stmt]) -> Result<()> {
        for s in list.iter_mut() {
            for e in stmt_exprs_mut(s) {
                self.expr(e)?;
            }
            for b in blocks_mut(s) {
                self.block(b)?;
            }
        }
        Ok(())
    }

    /// The `#[stack_obj]` slot of the callable `e` calls, and its name.
    fn slot(&self, e: &V2Expr) -> Option<(StackObjSlot, String)> {
        self.params.slot_of(e, self.sim_caller)
    }

    pub(super) fn expr(&self, e: &mut V2Expr) -> Result<()> {
        let span = e.span();
        let at = self.slot(e);
        let args: &mut Vec<CallArg> = match e {
            V2Expr::Call { args, .. } | V2Expr::MethodCall { args, .. } => args,
            V2Expr::Block { body, .. } | V2Expr::Closure { body, .. } => {
                return self.block(body);
            }
            other => {
                for c in children_mut(other) {
                    self.expr(c)?;
                }
                return Ok(());
            }
        };
        for a in args.iter_mut() {
            self.expr(&mut a.value)?;
        }
        if let Some((slot, name)) = at {
            let StackObjSlot {
                index,
                count,
                lead,
                ref param,
            } = slot;
            let staged = staged_tail(args);
            let given = args.len() - usize::from(staged);
            let Some(k) = stack_obj_arg(args, &slot) else {
                let passes = given.saturating_sub(lead);
                return Err(Error::at(
                    span,
                    format!(
                        "'{name}' takes {count} argument(s) after its Sim and contexts, and this call passes {passes}: it leaves out '#[stack_obj] {param}', the object the cursor holds ('{name}' takes it as argument {} of the {count} after its Sim and contexts): pass 'stack_obj', a handle, or an object value there",
                        index + 1
                    ),
                ));
            };
            let arg = &args[k];
            if !is_cursor(&arg.value) {
                // A trailing `temps(..)` (or `call_with_temps!(..)`) stages the callee's other
                // parameters in the temps: the cursor's argument comes right before it.
                let place = if !staged {
                    format!(
                        "as argument {} of the {count} after its Sim and contexts",
                        index + 1
                    )
                } else if args
                    .last()
                    .is_some_and(|a| crate::v2::temp_args::is_with_temps_marker(&a.value))
                {
                    "as the call's last argument inside 'call_with_temps!(..)'".to_owned()
                } else {
                    "right before its 'temps(..)'".to_owned()
                };
                return Err(Error::at(
                    arg.span,
                    format!(
                        "a '#[stack_obj]' argument is the object the cursor holds: pass a handle ('let o: Object = ..;'), a '#[stack_obj]' parameter, 'stack_obj', or, in a tree not entered with a Sim, an object value (moved into the cursor first) in a call at the root of an expression statement, 'let', assignment, 'if' condition or 'return' value (under '!', '?' or 'unsafe'), whose other operands are values that neither read nor move the cursor ('{name}' takes it {place}, as '#[stack_obj] {param}')"
                    ),
                ));
            }
            args.remove(k);
        }
        self.callee(e)
    }

    /// Strips the callee (or receiver) of call `e`.
    fn callee(&self, e: &mut V2Expr) -> Result<()> {
        if let V2Expr::Call { callee, .. }
        | V2Expr::MethodCall {
            receiver: callee, ..
        } = e
        {
            self.expr(callee)?;
        }
        Ok(())
    }
}

/// The direct subexpressions of `e` other than a call's arguments, mutably.
pub(crate) fn children_mut(e: &mut V2Expr) -> Vec<&mut V2Expr> {
    match e {
        V2Expr::Tuple(_, items) | V2Expr::Array(_, items) => items.iter_mut().collect(),
        V2Expr::Field { base, .. } => vec![base],
        V2Expr::Index { base, index, .. } => vec![base, index],
        V2Expr::Deref { inner, .. }
        | V2Expr::Unsafe { inner, .. }
        | V2Expr::MutRef { inner, .. }
        | V2Expr::Unary { inner, .. }
        | V2Expr::Try { inner, .. } => vec![inner],
        V2Expr::Binary { lhs, rhs, .. } => vec![lhs, rhs],
        V2Expr::Match {
            scrutinee, arms, ..
        } => std::iter::once(scrutinee.as_mut())
            .chain(arms.iter_mut().map(|a| &mut a.value))
            .collect(),
        V2Expr::If {
            cond,
            then_value,
            else_value,
            ..
        } => vec![cond, then_value, else_value],
        _ => Vec::new(),
    }
}
