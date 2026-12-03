//! The whole draw `place = random(n)?;` / `let x[: T] = random(n)?;`: it lowers exactly as the
//! statement `random(&mut place, n)?;`. The plain value `random(n)` (no `?`) is not touched: it
//! still draws into a fresh local and assigns that, as since v2.14, so existing sources keep
//! their bytes and an assignment's rules (a motive's clamp, among them).

use super::*;
use crate::v2::ast::{is_plain_random_range, plain_random_range_reads};

const RANGE_REFUSAL: &str = "'random(n)?' takes a literal, a constant, a local, a parameter, a temp, a 'bcon[N]' or a word of 'self', 'me' or 'stack_obj' as 'n' (write 'random(&mut place, n)?;' for any other range)";

/// The builtin `random(n)` call of a value written `random(n)` or `random(n)?`, with whether it
/// carries the `?`.
pub(super) struct RandomValue<'e> {
    call: &'e V2Expr,
    tried: bool,
}

impl<'a> TreeLowerer<'a> {
    /// `value` as the builtin draw `random(n)` / `random(n)?`: one argument that is not `&mut`,
    /// with no user function or tree named `random` in scope.
    pub(super) fn builtin_random_value<'e>(
        &self,
        value: &'e V2Expr,
    ) -> Result<Option<RandomValue<'e>>> {
        let (call, tried) = match value {
            V2Expr::Try { inner, .. } => (inner.as_ref(), true),
            v => (v, false),
        };
        let V2Expr::Call {
            span,
            callee,
            type_args,
            args,
        } = call
        else {
            return Ok(None);
        };
        if !matches!(callee.as_ref(), V2Expr::Ident(_, n) if n == "random")
            || !type_args.is_empty()
            || !matches!(args.as_slice(), [a] if !matches!(a.value, V2Expr::MutRef { .. }))
            || self
                .env
                .lookup_fn(&self.owner_module, "random", self.in_object_scope)
                .is_some()
            || self.user_callable_named(callee, *span)?
        {
            return Ok(None);
        }
        Ok(Some(RandomValue { call, tried }))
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

    /// Lowers `random(&mut target, n)[?];` for the draw `target = random(n)[?]`.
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
        let stmt = if draw.tried {
            V2Expr::Try {
                span: *span,
                inner: Box::new(call),
            }
        } else {
            call
        };
        self.lower_expr_stmt(&stmt)
    }

    /// `target op= random(n)[?];` after the assignment's own checks: `Ok(true)` when lowered as
    /// the whole draw `random(&mut target, n)?;`, `Ok(false)` for the plain value (no `?`), which
    /// keeps its draw into a fresh local. `random(n)?` anywhere else is an error.
    pub(super) fn lower_random_assign(
        &mut self,
        span: Span,
        target: &V2Expr,
        op: V2AssignOp,
        draw: &RandomValue<'_>,
    ) -> Result<bool> {
        if !draw.tried {
            return Ok(false);
        }
        let why = if op != V2AssignOp::Set {
            "'random(n)?' cannot be used with a compound assignment: it is a whole draw, 'place = random(n)?;' or 'let x = random(n)?;'"
        } else if !self.plain_range(draw) {
            RANGE_REFUSAL
        } else if !self.random_draws_into(target, draw) {
            "'place = random(n)?;' draws into the place itself, which must be a local, a parameter, a temp or an object attribute ('random(&mut place, n)?;' stores into other cells, by the Random Number node's own rules)"
        } else {
            self.lower_random_draw(target, draw)?;
            return Ok(true);
        };
        Err(Error::at(span, why))
    }

    fn plain_range(&self, draw: &RandomValue<'_>) -> bool {
        matches!(draw.call, V2Expr::Call { args, .. }
            if is_plain_random_range(&args[0].value, &|n| self.lookup_var(n).is_some()))
    }

    /// `let name[: ty] = random(n)?;`: `let name: ty;` then the draw into it. `Ok(false)`
    /// (nothing emitted) for the plain value `random(n)`, which keeps its fresh local.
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
        if !draw.tried {
            return Ok(false);
        }
        let resolved = match ty {
            Some(t) => {
                self.env
                    .resolve_value_type(t, &self.owner_module, self.in_object_scope, span)?
            }
            None => ValueType::I16,
        };
        let range = &args[0].value;
        let refusal = if !matches!(resolved, ValueType::I16) {
            Some(format!(
                "'let {name}: {} = random(n)?;': the draw writes an i16",
                self.env.display_value_type(&resolved)
            ))
        } else if !self.plain_range(draw) {
            Some(RANGE_REFUSAL.to_owned())
        } else if plain_random_range_reads(range, name) {
            Some(format!(
                "'let {name} = random(n)?;': 'n' reads the '{name}' this binding shadows (compute 'n' into a local first)"
            ))
        } else {
            None
        };
        if let Some(why) = refusal {
            return Err(Error::at(span, why));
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
