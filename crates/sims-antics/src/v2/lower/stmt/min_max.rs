//! `a.min(b)` and `a.max(b)` on `i16` values (v3.3 Wave 9C-1).
//!
//! The value is Rust's `Ord::min` / `Ord::max`: the smaller (larger) of the two, either one
//! when they are equal. Each form is a spelling that already compiled, evaluated in Rust's
//! order (the receiver, then the bound):
//! - `place = place.min(b);` is `if place > b { place = b; }` (`.max`: `<`), two nodes, for a
//!   place whose stores nothing could notice: an `i16` cell of the Wave 9A-1 in-place `if`
//!   ([`super::in_place_if_store`]), with a bound that is not the place's word.
//! - `place = e.min(b);`, for such a place, is `place = e;` then the `if`. The place holds `e`
//!   before it holds the result, and the bound is read after that store, so the bound must be
//!   one whose read can neither fault nor run a node nor name the place
//!   ([`TreeLowerer::after_store_operand`]): a fault between the two would leave `e` in the
//!   place, where the value form leaves the place as it was.
//! - `let x = e.min(b);` is `let x = e;` then `if x > b { x = b; }`. A bound that names `x`
//!   (an outer binding or constant of that name) is read before the binding instead, by the
//!   value form.
//! - Any other `a.min(b)` is a value. With a plain `a` it is `if a < b { a } else { b }`
//!   (`.max`: `>`), with the lowering an `if` value has there. Otherwise `a` is lowered once
//!   into a scratch local, which then takes `b` where `b` is smaller (larger), as the `let`
//!   form does.
//!
//! In each form the bound `b` is a plain operand ([`is_plain_random_range`]: a literal, a
//! constant, a binding, or a word of `self`, `me` or `stack_obj` with a literal index). Such
//! an operand has no side effect and nothing changes it between its two reads, so reading it
//! twice gives the value read once. Any other bound is refused with a note to bind it first.
//! The operands' types are checked without emitting anything ([`TreeLowerer::quiet_value`]).

use super::*;
use crate::v2::ast::{is_plain_random_range, plain_random_range_reads};

/// `receiver.min(bound)` / `receiver.max(bound)`: the receiver, the bound and whether it is
/// `min`. A closure or `&mut` argument is some other method's, and is left to it.
fn min_max_call(e: &V2Expr) -> Option<(&V2Expr, &V2Expr, bool)> {
    let V2Expr::MethodCall {
        receiver,
        method,
        type_args,
        args,
        ..
    } = e
    else {
        return None;
    };
    let is_min = match method.as_str() {
        "min" => true,
        "max" => false,
        _ => return None,
    };
    let [arg] = args.as_slice() else {
        return None;
    };
    if !type_args.is_empty() || matches!(arg.value, V2Expr::MutRef { .. } | V2Expr::Closure { .. })
    {
        return None;
    }
    Some((receiver, &arg.value, is_min))
}

/// The refusal of an operand `.min(..)` / `.max(..)` cannot read twice.
fn not_plain(span: Span, method: &str, what: &str) -> Error {
    Error::at(
        span,
        format!(
            "'.{method}(..)' needs a plain {what} here (a literal, a constant, a binding, or a word of 'self' or 'stack_obj' with a literal index): bind the value with 'let' first"
        ),
    )
}

/// `a op b`.
fn binary(span: Span, lhs: &V2Expr, op: V2BinOp, rhs: &V2Expr) -> V2Expr {
    V2Expr::Binary {
        span,
        lhs: Box::new(lhs.clone()),
        op,
        rhs: Box::new(rhs.clone()),
    }
}

impl<'a> TreeLowerer<'a> {
    /// [`min_max_call`] where `.min` / `.max` is the builtin: no tree, hook or helper of the
    /// scope has the name (one that does is called in its place, as `x.intersects(..)` is;
    /// `temp_bindings` reads the builtin as a call there too, `UserFlagTestGuard`).
    fn builtin_min_max<'e>(&self, e: &'e V2Expr) -> Option<(&'e V2Expr, &'e V2Expr, bool)> {
        let call = min_max_call(e)?;
        let method = if call.2 { "min" } else { "max" };
        let user = self.env.trees.contains_key(method)
            || self.env.lifecycle_trees.contains_key(method)
            || self
                .env
                .lookup_fn_ref(&self.owner_module, method, true)
                .is_some();
        (!user).then_some(call)
    }

    fn plain_operand(&self, e: &V2Expr) -> bool {
        is_plain_random_range(e, &|n| self.lookup_var(n).is_some())
    }

    /// `e` lowered as a value with nothing emitted, for a check: a plain operand's own nodes
    /// (the cursor switch of a definition word, say) would run before the statement's.
    pub(in crate::v2::lower) fn quiet_value(&mut self, e: &V2Expr) -> Result<(String, ValueType)> {
        let mut out = None;
        self.check_discarded(|s| {
            out = Some(s.lower_value_expr(e)?);
            Ok(())
        })?;
        Ok(out.expect("a lowered value"))
    }

    /// Whether `e` is an `i16` operand that may be read after a store into a destination it
    /// does not name: its read neither faults nor runs a node, and reaches no object's word
    /// (which may be past the attributes of whatever runs the tree, or be the destination
    /// through the cursor). Such an operand is an integer literal, a constant of the file (a
    /// `const`, or an entry of a BCON table the file declares: an extern entry may be
    /// absent), a local, or `temp[N]`. Nothing is emitted.
    pub(in crate::v2::lower) fn after_store_operand(&mut self, e: &V2Expr) -> Result<bool> {
        let local = matches!(e, V2Expr::Ident(_, n)
            if matches!(self.lookup_var(n), Some(Binding::Local { .. })));
        let known_bcon = matches!(self.bcon_field_ref(e), Some(Ok((_, Some(_)))));
        let shape = match e {
            V2Expr::Int(..) | V2Expr::Ident(..) | V2Expr::Path(..) => true,
            V2Expr::Unary {
                op: crate::v2::ast::V2UnaryOp::Neg,
                inner,
                ..
            } => matches!(inner.as_ref(), V2Expr::Int(..)),
            V2Expr::Index { base, index, .. } => {
                matches!(base.as_ref(), V2Expr::Ident(_, b) if b == "temp" && self.lookup_var(b).is_none())
                    && matches!(index.as_ref(), V2Expr::Int(..))
            }
            _ => false,
        };
        if !shape {
            return Ok(false);
        }
        let Ok((air, ty)) = self.quiet_value(e) else {
            return Ok(false);
        };
        Ok(ty == ValueType::I16
            && (air.parse::<i16>().is_ok()
                || local
                || (known_bcon && air.starts_with("bcon["))
                || bare_temp(&air).is_some()))
    }

    /// Checks that the plain operand `e` of `.min` / `.max` is an `i16`, emitting nothing.
    fn check_min_max_operand(&mut self, e: &V2Expr, method: &str) -> Result<String> {
        let (air, ty) = self.quiet_value(e)?;
        if ty != ValueType::I16 {
            return Err(Error::at(
                e.span(),
                format!(
                    "'.{method}(..)' compares 'i16' values, found '{}'",
                    self.env.display_value_type(&ty)
                ),
            ));
        }
        Ok(air)
    }

    /// `a.min(b)` (`a.max(b)`), when `e` is such a call, lowered as a value: the value
    /// `if a < b { a } else { b }` (`>`) for a plain `a`; otherwise `a` lowered once into a
    /// scratch local, then `if local > b { local = b; }` (`<`). Both operands are `i16`s, and
    /// `b` is plain, or it is an error.
    pub(in crate::v2::lower) fn lower_min_max_value(
        &mut self,
        e: &V2Expr,
    ) -> Result<Option<(String, ValueType)>> {
        let Some((receiver, bound, is_min)) = self.builtin_min_max(e) else {
            return Ok(None);
        };
        let method = if is_min { "min" } else { "max" };
        if !self.plain_operand(bound) {
            return Err(not_plain(bound.span(), method, "bound"));
        }
        let span = e.span();
        if self.plain_operand(receiver) {
            self.check_min_max_operand(receiver, method)?;
            self.check_min_max_operand(bound, method)?;
            let op = if is_min { V2BinOp::Lt } else { V2BinOp::Gt };
            let value = V2Expr::If {
                span,
                cond: Box::new(binary(span, receiver, op, bound)),
                then_value: Box::new(receiver.clone()),
                else_value: Box::new(bound.clone()),
            };
            return self.lower_value_expr(&value).map(Some);
        }
        self.check_min_max_operand(bound, method)?;
        let (a, ty) = self.lower_value_expr(receiver)?;
        if ty != ValueType::I16 {
            return Err(Error::at(
                receiver.span(),
                format!(
                    "'.{method}(..)' compares 'i16' values, found '{}'",
                    self.env.display_value_type(&ty)
                ),
            ));
        }
        // The receiver's value is copied before the bound is lowered: the bound's own nodes
        // (a cursor switch) may change the word it was read from.
        let dest = self.fresh("minmax");
        self.emit_let(&dest, a);
        let (b, _) = self.lower_value_expr(bound)?;
        self.open_if(mir::Cond::cmp(
            &dest,
            if is_min { ">" } else { "<" },
            b.as_str(),
        ));
        self.emit_store(&dest, ":=", b.as_str());
        self.close();
        Ok(Some((dest, ValueType::I16)))
    }

    /// `target op= value;` where `value` is `a.min(b)` / `a.max(b)`, after the assignment's
    /// own checks (`lval` is `target` resolved): `target = a;` (left out where `target` is
    /// `a`) and the in-place `if`, where the store is plain `=` and the cell takes it
    /// ([module docs](self)); else the assignment of the `if` value for a plain `a`.
    /// `Ok(false)` when `value` is no such call, or for the assignment's own lowering of the
    /// value.
    pub(in crate::v2::lower) fn lower_min_max_assign(
        &mut self,
        span: Span,
        target: &V2Expr,
        op: V2AssignOp,
        value: &V2Expr,
        lval: &LValue,
    ) -> Result<bool> {
        let Some((receiver, bound, is_min)) = self.builtin_min_max(value) else {
            return Ok(false);
        };
        let method = if is_min { "min" } else { "max" };
        if op == V2AssignOp::Set
            && let LValue::Direct { air, ty } = lval
            && *ty == ValueType::I16
            && super::in_place_if_store(air, op, &[bound])
            && self.plain_operand(bound)
        {
            let place = canonical_air_cell(air);
            let bound_air = self.check_min_max_operand(bound, method)?;
            let same = self.plain_operand(receiver)
                && canonical_air_cell(&self.quiet_value(receiver)?.0) == place;
            // `place = e;` runs before the bound is read: the bound must be read safely there.
            if canonical_air_cell(&bound_air) != place
                && (same || self.after_store_operand(bound)?)
            {
                if !same {
                    self.lower_desugared_stmt(&V2Stmt::Assign {
                        span,
                        target: target.clone(),
                        op,
                        value: receiver.clone(),
                        pad4: None,
                    })?;
                }
                let test = if is_min { V2BinOp::Gt } else { V2BinOp::Lt };
                return self
                    .lower_desugared_stmt(&V2Stmt::If {
                        span: value.span(),
                        cond: binary(value.span(), target, test, bound),
                        then_body: vec![V2Stmt::Assign {
                            span,
                            target: target.clone(),
                            op,
                            value: bound.clone(),
                            pad4: None,
                        }],
                        else_body: Vec::new(),
                    })
                    .map(|()| true);
            }
        }
        // A plain receiver's value is an `if` value, which the assignment may store in place;
        // any other is left to the assignment, which lowers it as a value.
        if !self.plain_operand(receiver) {
            return Ok(false);
        }
        if !self.plain_operand(bound) {
            return Err(not_plain(bound.span(), method, "bound"));
        }
        self.check_min_max_operand(receiver, method)?;
        self.check_min_max_operand(bound, method)?;
        let test = if is_min { V2BinOp::Lt } else { V2BinOp::Gt };
        let value = V2Expr::If {
            span: value.span(),
            cond: Box::new(binary(value.span(), receiver, test, bound)),
            then_value: Box::new(receiver.clone()),
            else_value: Box::new(bound.clone()),
        };
        self.lower_desugared_stmt(&V2Stmt::Assign {
            span,
            target: target.clone(),
            op,
            value,
            pad4: None,
        })
        .map(|()| true)
    }

    /// `let name[: ty] = e.min(b);` (`.max`): `let name[: ty] = e;`, then
    /// `if name > b { name = b; }` (`<`). `Ok(false)` (nothing emitted) when `init` is no such
    /// call, or when the bound names `name` (the value form then reads it before the binding).
    /// The bound must be a plain operand.
    pub(in crate::v2::lower) fn lower_min_max_let(
        &mut self,
        span: Span,
        name: &str,
        ty: Option<&V2Type>,
        init: &V2Expr,
        slot: Option<u8>,
    ) -> Result<bool> {
        let Some((receiver, bound, is_min)) = self.builtin_min_max(init) else {
            return Ok(false);
        };
        let method = if is_min { "min" } else { "max" };
        if !self.plain_operand(bound) {
            return Err(not_plain(bound.span(), method, "bound"));
        }
        // A bound naming `name` reads what the name meant before this `let`: the value form
        // reads it before the binding.
        if plain_random_range_reads(bound, name) {
            return Ok(false);
        }
        let bound_air = self.check_min_max_operand(bound, method)?;
        self.lower_let(span, name, ty, receiver, slot)?;
        if let Some(Binding::Local { ty, air_name }) = self.lookup_var(name) {
            if *ty != ValueType::I16 {
                let found = self.env.display_value_type(ty);
                return Err(Error::at(
                    receiver.span(),
                    format!("'.{method}(..)' compares 'i16' values, found '{found}'"),
                ));
            }
            // A `#[slot(N)]` binding is frame word `N`, which an earlier binding may name.
            if canonical_air_cell(air_name) == canonical_air_cell(&bound_air) {
                return Err(Error::at(
                    bound.span(),
                    format!(
                        "the bound of 'let {name} = ...{method}(..)' is the word the binding stores: bind it to another name first"
                    ),
                ));
            }
        }
        let place = V2Expr::Ident(span, name.to_owned());
        let test = if is_min { V2BinOp::Gt } else { V2BinOp::Lt };
        self.lower_desugared_stmt(&V2Stmt::If {
            span: init.span(),
            cond: binary(init.span(), &place, test, bound),
            then_body: vec![V2Stmt::Assign {
                span,
                target: place.clone(),
                op: V2AssignOp::Set,
                value: bound.clone(),
                pad4: None,
            }],
            else_body: Vec::new(),
        })?;
        Ok(true)
    }
}
