//! Get Direction To as builtins: `direction_to(target)` and `direction_from(from, target)`.
//!
//! The node stores the direction from one object to the stack object, in eighths of a turn
//! (0 to 7), into a word it names. Without a `from` operand it measures from the running
//! object (its object data word 11, its own ID). A `target` other than `stack_obj` points the
//! stack object at it for the node and puts it back after, as `distance_to` does.
//!
//! - In value position each builtin measures into a fresh local.
//! - `place = direction_to(..);`, `let x = direction_to(..);` and the statement
//!   `direction_to(&mut place, target);` (`direction_from(&mut place, from, target);`) measure
//!   straight into the place when it is a direct `i16` word of the frame or of this object (a
//!   local, a parameter, a temp or an attribute), which the node stores as an assignment would.
//!   Any other place takes the value.

use super::*;

/// The `from` a measure starts at: `None` for the running object.
type From<'e> = Option<&'e CallArg>;

/// `name` is one of the direction builtins.
pub(super) fn is_direction_name(name: &str) -> bool {
    matches!(name, "direction_to" | "direction_from")
}

impl<'a> TreeLowerer<'a> {
    /// `value` as a call of a direction builtin (no user function or tree of that name in
    /// scope), with its arguments: `(out, from, target)`, where `out` is the leading `&mut`
    /// argument of the statement form.
    pub(super) fn direction_call<'e>(
        &self,
        value: &'e V2Expr,
    ) -> Result<Option<(&'e str, Span, &'e [CallArg])>> {
        let V2Expr::Call {
            span,
            callee,
            type_args,
            args,
        } = value
        else {
            return Ok(None);
        };
        let V2Expr::Ident(_, name) = callee.as_ref() else {
            return Ok(None);
        };
        if !is_direction_name(name)
            || !type_args.is_empty()
            || self
                .env
                .lookup_fn(&self.owner_module, name, self.in_object_scope)
                .is_some()
            || self.user_callable_named(callee, *span)?
        {
            return Ok(None);
        }
        Ok(Some((name.as_str(), *span, args.as_slice())))
    }

    /// Splits a direction builtin's arguments into `(from, target)`, after an optional leading
    /// `&mut out` (`with_out`).
    fn direction_args<'e>(
        name: &str,
        args: &'e [CallArg],
        with_out: bool,
        span: Span,
    ) -> Result<(From<'e>, &'e CallArg)> {
        let rest = if with_out { args.get(1..) } else { Some(args) };
        match (name, rest) {
            ("direction_to", Some([target])) => Ok((None, target)),
            ("direction_from", Some([from, target])) => Ok((Some(from), target)),
            _ => {
                let usage = match (name, with_out) {
                    ("direction_to", false) => "direction_to(target)",
                    ("direction_to", true) => "direction_to(&mut out, target);",
                    (_, false) => "direction_from(from, target)",
                    (_, true) => "direction_from(&mut out, from, target);",
                };
                Err(Error::at(
                    span,
                    format!("expected {usage} (the direction in eighths of a turn, 0 to 7)"),
                ))
            }
        }
    }

    /// A direction builtin in value position: the measure into a fresh local.
    pub(super) fn lower_direction_value(
        &mut self,
        name: &str,
        args: &[CallArg],
        span: Span,
    ) -> Result<(String, ValueType)> {
        if args
            .first()
            .is_some_and(|a| matches!(a.value, V2Expr::MutRef { .. }))
        {
            return Err(Error::at(
                span,
                format!(
                    "'{name}(&mut out, ..)' is a statement; in value position write '{name}(..)' without 'out'"
                ),
            ));
        }
        let (from, target) = Self::direction_args(name, args, false, span)?;
        let out = self.fresh("dir");
        let air = self.emit_get_direction_to(target, from, Dest::Fresh(&out))?;
        Ok((air, ValueType::I16))
    }

    /// The statement `direction_to(&mut place, target);` / `direction_from(&mut place, from,
    /// target);`: `place` must be a direct `i16` word ([`Self::direction_word`]).
    pub(super) fn lower_direction_stmt(
        &mut self,
        name: &str,
        args: &[CallArg],
        span: Span,
    ) -> Result<()> {
        let (from, target) = Self::direction_args(name, args, true, span)?;
        let out = &args[0];
        let place = require_mut_ref(out, &format!("{name}(&mut out, ..)"))?;
        self.reject_read_only_sim_slot(place)?;
        self.check_place_mutable(place, out.span, "write a direction into 'self'")?;
        let Some(air) = self.direction_word(place) else {
            return Err(Error::at(
                out.span,
                format!(
                    "{name}(&mut out, ..): 'out' must be an i16 local, parameter, temp or attribute of this object (assign the value to any other place: 'place = {name}(..);')"
                ),
            ));
        };
        self.emit_get_direction_to(target, from, Dest::Word(&air))?;
        self.forget_saved_self(&air);
        Ok(())
    }

    /// `place = direction_to(..);` as the measure straight into `place`: `Ok(true)` when lowered
    /// so, `Ok(false)` (nothing emitted) when `place` is not a direct `i16` word or the
    /// assignment is compound, for the value path.
    pub(super) fn lower_direction_assign(
        &mut self,
        target: &V2Expr,
        op: V2AssignOp,
        value: &V2Expr,
    ) -> Result<bool> {
        let Some((name, span, args)) = self.direction_call(value)? else {
            return Ok(false);
        };
        if op != V2AssignOp::Set
            || args
                .first()
                .is_some_and(|a| matches!(a.value, V2Expr::MutRef { .. }))
        {
            return Ok(false);
        }
        let Some(air) = self.direction_word(target) else {
            return Ok(false);
        };
        let (from, to) = Self::direction_args(name, args, false, span)?;
        self.emit_get_direction_to(to, from, Dest::Word(&air))?;
        self.forget_saved_self(&air);
        Ok(true)
    }

    /// `let name[: i16] = direction_to(..);`: the measure straight into the new binding, whose
    /// name the arguments do not see yet. `Ok(false)` (nothing emitted) for any other `let`.
    pub(super) fn lower_direction_let(
        &mut self,
        span: Span,
        name: &str,
        ty: Option<&V2Type>,
        slot: Option<u8>,
        init: &V2Expr,
    ) -> Result<bool> {
        let Some((fname, call_span, args)) = self.direction_call(init)? else {
            return Ok(false);
        };
        if args
            .first()
            .is_some_and(|a| matches!(a.value, V2Expr::MutRef { .. }))
        {
            return Ok(false);
        }
        let resolved = match ty {
            Some(t) => {
                self.env
                    .resolve_value_type(t, &self.owner_module, self.in_object_scope, span)?
            }
            None => ValueType::I16,
        };
        if !matches!(resolved, ValueType::I16) {
            return Err(Error::at(
                span,
                format!(
                    "'let {name}: {} = {fname}(..);': a direction is an i16",
                    self.env.display_value_type(&resolved)
                ),
            ));
        }
        let (from, target) = Self::direction_args(fname, args, false, call_span)?;
        let air_name = self.local_air_name(name, slot, span)?;
        self.emit_get_direction_to(target, from, Dest::Let(&air_name))?;
        self.bind_var(
            name.to_owned(),
            Binding::Local {
                air_name,
                ty: resolved,
            },
        );
        Ok(true)
    }

    /// `place`'s `.air` word when the node may store into it as `place = value` would: a
    /// direct `i16` local, parameter, temp, frame word or attribute of this object. The node
    /// writes a motive through no word, and object data words by their own rules, so those,
    /// and every cell of another object, take the value instead.
    fn direction_word(&mut self, place: &V2Expr) -> Option<String> {
        // A place whose resolution emits code (a computed index, a borrowed cell) is left to
        // the value path, which resolves it once.
        if !self.pure_measure_operand(place) {
            return None;
        }
        let Ok(LValue::Direct { air, ty }) = self.resolve_borrowed_lvalue(place) else {
            return None;
        };
        let word = |prefix: &str| {
            air.strip_prefix(prefix)
                .and_then(|rest| rest.strip_suffix(']'))
                .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        };
        let local = !air.contains(['.', '[', ' ', '(']);
        (matches!(ty, ValueType::I16)
            && (local || word("temp[") || word("param[") || word("local[") || word("my.attr[")))
        .then_some(air)
    }

    /// Emits Get Direction To from `from` (the running object when `None`) to `target`, into
    /// `dest`; returns the word written.
    fn emit_get_direction_to(
        &mut self,
        target_arg: &CallArg,
        from_arg: From<'_>,
        dest: Dest<'_>,
    ) -> Result<String> {
        // Arguments are evaluated in order: `from`, then `target`. A `target` whose code may
        // write anything gets a copy of `from` first.
        let mut from = match from_arg {
            Some(arg) => Some(self.lower_direction_from(arg)?),
            None => None,
        };
        if !self.pure_measure_operand(&target_arg.value)
            && let Some(f) = from.take()
        {
            from = Some(self.snapshot_operand(f, "dir_from"));
        }
        let target = self.lower_direction_handle(target_arg)?;
        let moves = target != "stack_obj";
        // `from` is read after `stack_obj` moves to the target, which reads the target and
        // may fail: a `from` that names the stack object, or any but a local or a number (a
        // read that can neither fail nor wake an object, as object data word 25 does), is
        // copied before the move, so it is read first, as it is written.
        if moves && let Some(f) = from.take() {
            from = Some(if reads_stack_obj(&f) || !plain_word(&f) {
                self.snapshot_operand(f, "dir_from")
            } else {
                f
            });
        }
        let out = match dest {
            Dest::Fresh(name) | Dest::Let(name) => {
                self.inst(format!("let {name};"));
                name
            }
            Dest::Word(air) => air,
        };
        let saved = if moves {
            let saved = self.save_stack_obj_for_move();
            self.stack_op(mir::StackObjOp::Set(&target));
            saved
        } else {
            None
        };
        self.inst(match &from {
            Some(f) => format!("get_direction_to({out}, from: {f});"),
            None => format!("get_direction_to({out});"),
        });
        if moves {
            self.emit_restore_stack_obj(saved.as_deref());
        }
        Ok(out.to_owned())
    }

    /// [`Self::is_pure_single_operand`], or a frame word `local[N]` named by number: an
    /// operand of a measure (Get Direction To, Get Distance To) whose lowering emits no code.
    pub(super) fn pure_measure_operand(&self, e: &V2Expr) -> bool {
        self.is_pure_single_operand(e)
            || matches!(e, V2Expr::Index { base, index, .. }
                if matches!(base.as_ref(), V2Expr::Ident(_, b) if b == "local" && self.lookup_var(b).is_none())
                    && matches!(index.as_ref(), V2Expr::Int(..)))
    }

    /// The object a direction is measured to.
    fn lower_direction_handle(&mut self, arg: &CallArg) -> Result<String> {
        let (air, ty) = self.lower_value_expr(&arg.value)?;
        if !ty.is_object_handle() {
            return Err(Error::at(
                arg.span,
                format!(
                    "direction target must be an object, found '{}'",
                    self.env.display_value_type(&ty)
                ),
            ));
        }
        Ok(air)
    }

    /// The object a direction is measured from: an object or the `i16` word holding its ID.
    /// Global 34 is refused: the node stores into it, in place of the destination, when it
    /// names the object by it, and a copy of it read first may fail where the node's own read
    /// does not (an Expression reads it before the frame binds its pointer).
    fn lower_direction_from(&mut self, arg: &CallArg) -> Result<String> {
        let (air, ty) = self.lower_value_expr(&arg.value)?;
        if !ty.is_object_handle() && !i16_like(&ty) {
            return Err(Error::at(
                arg.span,
                format!(
                    "direction_from 'from' must be an object or an i16 object ID, found '{}'",
                    self.env.display_value_type(&ty)
                ),
            ));
        }
        if air == "global[34]" {
            return Err(Error::at(
                arg.span,
                "direction_from 'from' may not be global 34: the node stores the direction into that global when it names the object by it",
            ));
        }
        Ok(air)
    }
}

/// `air` is a local or a number: a read that can neither fail nor change anything. A
/// numbered word may be out of range, and object data word 25 wakes the object it is read
/// from.
fn plain_word(air: &str) -> bool {
    air.parse::<i64>().is_ok() || !air.contains(['.', '[', ' ', '(', ':'])
}

/// Where a measure stores its direction.
#[derive(Clone, Copy)]
enum Dest<'s> {
    /// A fresh local the value then names.
    Fresh(&'s str),
    /// A new `let` binding's local.
    Let(&'s str),
    /// A direct word ([`TreeLowerer::direction_word`]).
    Word(&'s str),
}
