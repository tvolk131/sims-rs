//! The draw `place = random(n);` / `let x[: i16] = random(n);`: where the place is an `i16`
//! local or `temp[0..=7]` and `n` a plain range, it lowers exactly as the statement
//! `random(&mut place, n);`, one Random Number node straight into the place. Any other place or range keeps the value's
//! own lowering: a draw into a fresh local, then an assignment (with an assignment's rules, a
//! motive's clamp among them).
//!
//! The offset draw `place = random(n) + c;` / `let x = random(n) - c;` (v3.3 Wave 9C-1), with `c`
//! an operand that does not read the place, lowers as the draw straight into the place
//! and then `place += c` (`-=`), with no scratch local: the draw lands in a word nothing reads
//! before the add, and `c` reads the same word before or after it. `c` is read after the
//! draw's store, so it is one whose read can neither fault nor run a node (a literal, a file
//! constant, a local or `temp[N]`): an attribute past the object's count, read there, would
//! fault with the draw already in the place.
//!
//! `random` never fails: the Random Number node draws or faults (a zero range) and never takes
//! its false branch (`crates/sims-vm/src/primitives/random.rs`), so `random(..)?` and `random`
//! as a condition are refused ([`RANDOM_NEVER_FAILS`]).

use super::*;
use crate::v2::ast::{is_plain_random_range, plain_random_range_reads};

/// The refusal of `random(..)?` and of `random(&mut place, n)` as a condition or value.
pub(in crate::v2::lower) const RANDOM_NEVER_FAILS: &str = "'random' never fails: the Random Number node draws or faults (a zero range) and never branches false, so it has no result to test and takes no '?' (write 'place = random(n);' or 'random(&mut place, n);')";

/// The builtin `random(n)` call of a value written `random(n)`.
pub(in crate::v2::lower) struct RandomValue<'e> {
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
    pub(in crate::v2::lower) fn builtin_random_value<'e>(
        &self,
        value: &'e V2Expr,
    ) -> Result<Option<RandomValue<'e>>> {
        if let V2Expr::Try { span, inner, .. } = value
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

    /// Whether `random(&mut target, n)` behaves exactly as `target = draw` (a draw into a fresh
    /// local, then the assignment) would: `target` is an `i16` local or `temp[0..=7]`. The Random
    /// Number node probes its destination before it draws, while the assignment stores after the
    /// draw, so a destination that can fault (a parameter past the frame's count, an attribute
    /// past the object's) would fault there without advancing the random stream. Locals and the
    /// eight temps always resolve, and every other cell keeps the value's own lowering (a motive's
    /// clamp, data words 2, 3 and 11, among them).
    fn random_draws_into(&mut self, target: &V2Expr) -> bool {
        let Ok(LValue::Direct { air, ty }) = self.resolve_borrowed_lvalue(target) else {
            return false;
        };
        let temp = air
            .strip_prefix("temp[")
            .and_then(|rest| rest.strip_suffix(']'))
            .and_then(|n| n.parse::<u8>().ok())
            .is_some_and(|n| n < 8);
        let local = !air.contains(['.', '[', ' ']);
        matches!(ty, ValueType::I16) && (local || temp)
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
    pub(in crate::v2::lower) fn lower_random_assign(
        &mut self,
        target: &V2Expr,
        op: V2AssignOp,
        draw: &RandomValue<'_>,
    ) -> Result<bool> {
        if op != V2AssignOp::Set || !self.plain_range(draw) || !self.random_draws_into(target) {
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
        self.emit_decl(&air_name);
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

    /// `random(n) + c` / `random(n) - c`: the draw, the store operator and `c`, where `n` is a
    /// plain range and `c` an `i16` read safely after a store
    /// ([`Self::after_store_operand`]: a literal, a file constant, a local or `temp[N]`).
    /// Nothing is emitted.
    fn builtin_random_offset<'e>(
        &mut self,
        value: &'e V2Expr,
    ) -> Result<Option<(RandomValue<'e>, V2AssignOp, &'e V2Expr)>> {
        let V2Expr::Binary { lhs, op, rhs, .. } = value else {
            return Ok(None);
        };
        let op = match op {
            V2BinOp::Add => V2AssignOp::Add,
            V2BinOp::Sub => V2AssignOp::Sub,
            _ => return Ok(None),
        };
        let Some(draw) = self.builtin_random_value(lhs)? else {
            return Ok(None);
        };
        // `c` is read after the draw has stored into the place, so a read that could fault
        // (or run a node) there would leave the draw behind where the value's lowering leaves
        // the place as it was.
        if !self.plain_range(&draw) || !self.after_store_operand(rhs)? {
            return Ok(None);
        }
        Ok(Some((draw, op, rhs)))
    }

    /// `let name[: i16] = random(n) + c;` (or `- c`): the draw into `name`
    /// ([`Self::lower_random_let`]), then `name += c`. `Ok(false)` (nothing emitted) for the
    /// value's own lowering: no such value, or a `c` that reads the `name` the binding shadows.
    pub(super) fn lower_random_offset_let(
        &mut self,
        span: Span,
        name: &str,
        ty: Option<&V2Type>,
        slot: Option<u8>,
        init: &V2Expr,
    ) -> Result<bool> {
        let Some((draw, op, offset)) = self.builtin_random_offset(init)? else {
            return Ok(false);
        };
        if plain_random_range_reads(offset, name)
            || !self.lower_random_let(span, name, ty, slot, &draw)?
        {
            return Ok(false);
        }
        self.lower_desugared_stmt(&V2Stmt::Assign {
            span,
            target: V2Expr::Ident(span, name.to_owned()),
            op,
            value: offset.clone(),
            pad4: None,
        })?;
        Ok(true)
    }

    /// `target = random(n) + c;` (or `- c`) after the assignment's own checks: the draw into
    /// `target` (an `i16` local or `temp[0..=7]`, as [`Self::lower_random_assign`] takes),
    /// then `target += c`, where `c` does not read the target's binding. `Ok(false)` (nothing
    /// emitted) for the value's own lowering.
    pub(in crate::v2::lower) fn lower_random_offset_assign(
        &mut self,
        target: &V2Expr,
        op: V2AssignOp,
        value: &V2Expr,
    ) -> Result<bool> {
        if op != V2AssignOp::Set {
            return Ok(false);
        }
        let root = match target {
            V2Expr::Ident(_, n) => n,
            V2Expr::Index { base, .. } => match base.as_ref() {
                V2Expr::Ident(_, b) => b,
                _ => return Ok(false),
            },
            _ => return Ok(false),
        };
        let Some((draw, add, offset)) = self.builtin_random_offset(value)? else {
            return Ok(false);
        };
        if plain_random_range_reads(offset, root) || !self.random_draws_into(target) {
            return Ok(false);
        }
        self.lower_random_draw(target, &draw)?;
        self.lower_desugared_stmt(&V2Stmt::Assign {
            span: value.span(),
            target: target.clone(),
            op: add,
            value: offset.clone(),
            pad4: None,
        })?;
        Ok(true)
    }
}
