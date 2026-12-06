//! The draw `place = random(n);` / `let x[: i16] = random(n);`: where the place is a direct
//! `i16` word and `n` a plain range, it lowers exactly as the statement `random(&mut place, n);`,
//! one Random Number node straight into the place. Any other place or range keeps the value's
//! own lowering: a draw into a fresh local, then an assignment (with an assignment's rules, a
//! motive's clamp among them).
//!
//! `random` never fails: the Random Number node draws or faults (a zero range) and never takes
//! its false branch (`crates/sims-vm/src/primitives/random.rs`), so `random(..)?` and `random`
//! as a condition are refused ([`RANDOM_NEVER_FAILS`]).

use super::*;
use crate::v2::ast::{is_plain_random_range, plain_random_range_reads};

/// The refusal of `random(..)?` and of `random(&mut place, n)` as a condition or value.
pub(in crate::v2::lower) const RANDOM_NEVER_FAILS: &str = "'random' never fails: the Random Number node draws or faults (a zero range) and never branches false, so it has no result to test and takes no '?' (write 'place = random(n);' or 'random(&mut place, n);')";

/// The builtin `random(n)` call of a value written `random(n)`.
pub(super) struct RandomValue<'e> {
    call: &'e V2Expr,
}

impl<'a> TreeLowerer<'a> {
    /// Whether `callee` names the builtin `random`: no user function or tree of that name is in
    /// scope.
    pub(in crate::v2::lower) fn is_builtin_random(
        &self,
        callee: &V2Expr,
        span: Span,
    ) -> Result<bool> {
        Ok(matches!(callee, V2Expr::Ident(_, n) if n == "random")
            && self
                .env
                .lookup_fn(&self.owner_module, "random", self.in_object_scope)
                .is_none()
            && !self.user_callable_named(callee, span)?)
    }

    /// `value` as the builtin draw `random(n)`: one argument that is not `&mut`, with no user
    /// function or tree named `random` in scope. `random(..)?` is refused
    /// ([`RANDOM_NEVER_FAILS`]).
    pub(super) fn builtin_random_value<'e>(
        &self,
        value: &'e V2Expr,
    ) -> Result<Option<RandomValue<'e>>> {
        if let V2Expr::Try { span, inner } = value
            && let V2Expr::Call { callee, .. } = inner.as_ref()
            && self.is_builtin_random(callee, *span)?
        {
            return Err(Error::at(*span, RANDOM_NEVER_FAILS));
        }
        let V2Expr::Call {
            span,
            callee,
            type_args,
            args,
        } = value
        else {
            return Ok(None);
        };
        if !type_args.is_empty()
            || !matches!(args.as_slice(), [a] if !matches!(a.value, V2Expr::MutRef { .. }))
            || !self.is_builtin_random(callee, *span)?
        {
            return Ok(None);
        }
        Ok(Some(RandomValue { call: value }))
    }

    /// Whether `random(&mut target, n)` stores the draw as `target = draw` would: `target` is a
    /// direct `i16` local, parameter, temp or attribute word. The Random Number node writes a
    /// motive unclamped and object data words 2, 3 and 11 by their own rules, so those cells, and
    /// every other engine word, keep the statement form.
    fn random_draws_into(&mut self, target: &V2Expr, draw: &RandomValue<'_>) -> bool {
        let V2Expr::Call { args, .. } = draw.call else {
            return false;
        };
        let Ok(lval) = self.resolve_borrowed_lvalue(target) else {
            return false;
        };
        let LValue::Direct { air, ty } = &lval else {
            return false;
        };
        let word = |prefix: &str| {
            air.strip_prefix(prefix)
                .and_then(|rest| rest.strip_suffix(']'))
                .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        };
        let local = !air.contains(['.', '[', ' ']);
        matches!(ty, ValueType::I16)
            && (local || word("temp[") || word("param[") || word("my.attr[") || word("stack.attr["))
            && !(self.expr_may_move_cursor(&args[0].value)
                && Self::stack_cell_store(&lval).is_some())
    }

    /// Lowers `random(&mut target, n);` for the draw `target = random(n)`.
    fn lower_random_draw(&mut self, target: &V2Expr, draw: &RandomValue<'_>) -> Result<()> {
        let V2Expr::Call {
            span, callee, args, ..
        } = draw.call
        else {
            unreachable!("builtin_random_value returns a call");
        };
        let dst = CallArg {
            span: target.span(),
            value: V2Expr::MutRef {
                span: target.span(),
                inner: Box::new(target.clone()),
            },
        };
        let call = V2Expr::Call {
            span: *span,
            callee: callee.clone(),
            type_args: Vec::new(),
            args: vec![dst, args[0].clone()],
        };
        self.lower_expr_stmt(&call)
    }

    /// `target op= random(n);` after the assignment's own checks: `Ok(true)` when lowered as the
    /// statement `random(&mut target, n);` (a plain `=`, a plain range and a place the node
    /// stores as the assignment would), `Ok(false)` for the value's own lowering.
    pub(super) fn lower_random_assign(
        &mut self,
        target: &V2Expr,
        op: V2AssignOp,
        draw: &RandomValue<'_>,
    ) -> Result<bool> {
        if op != V2AssignOp::Set || !self.plain_range(draw) || !self.random_draws_into(target, draw)
        {
            return Ok(false);
        }
        self.lower_random_draw(target, draw)?;
        Ok(true)
    }

    fn plain_range(&self, draw: &RandomValue<'_>) -> bool {
        matches!(draw.call, V2Expr::Call { args, .. }
            if is_plain_random_range(&args[0].value, &|n| self.lookup_var(n).is_some()))
    }

    /// `let name[: i16] = random(n);`: `let name: i16;` then the draw into it. `Ok(false)`
    /// (nothing emitted) for the value's own lowering: another type, a range that is not plain,
    /// or one that reads the `name` the binding shadows.
    pub(super) fn lower_random_let(
        &mut self,
        span: Span,
        name: &str,
        ty: Option<&V2Type>,
        slot: Option<u8>,
        draw: &RandomValue<'_>,
    ) -> Result<bool> {
        let V2Expr::Call { args, .. } = draw.call else {
            return Ok(false);
        };
        let resolved = match ty {
            Some(t) => {
                self.env
                    .resolve_value_type(t, &self.owner_module, self.in_object_scope, span)?
            }
            None => ValueType::I16,
        };
        if !matches!(resolved, ValueType::I16)
            || !self.plain_range(draw)
            || plain_random_range_reads(&args[0].value, name)
        {
            return Ok(false);
        }
        let air_name = self.local_air_name(name, slot, span)?;
        // As `let name: ty;` (the `LetUninit` arm) does.
        self.line(format!("let {air_name};"));
        self.bind_var(
            name.to_owned(),
            Binding::Local {
                air_name,
                ty: resolved,
            },
        );
        self.lower_random_draw(&V2Expr::Ident(span, name.to_owned()), draw)?;
        Ok(true)
    }
}
