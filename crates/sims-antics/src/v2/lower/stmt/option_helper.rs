//! Inline helpers returning `Option<T>` and Rust's `?` on an `Option` (v3.3 Wave 7A-1).
//!
//! A `fn pick(&self, ..) -> Option<T>` helper inlines as a `bool` helper: `Some(v)` stores `v`
//! in a local of its caller and returns true, `None` returns false. The caller's form names
//! that local:
//!
//! - `if let Some(v) = self.pick(..) { .. } else { .. }` is
//!   `if self.pick(..) { let v = <slot>; .. } else { .. }`;
//! - `let Some(v) = self.pick(..) else { .. };` is `if !self.pick(..) { .. }`, `v` the slot;
//! - `self.pick(..)?` is `if !self.pick(..) { return None; }`, its value the slot. It needs an
//!   innermost function that is a helper returning `Option` (a tree body's `?` keeps the
//!   error exit, which corpus trees rely on, so `?` on a helper there is refused);
//! - `.unwrap_or(d)`, `.unwrap_or_else(|| d)`, `.is_some()` and `.is_none()` are the
//!   `if let` and tests 6B-1 gives an `Option` tree's call;
//! - `self.pick(..);` discards it. Any other use (a plain value or condition) is refused.
//!
//! In a helper returning `Option`, `?` on any `Option` (a tree's, a helper's, a `try_lock`)
//! returns `None` from the helper, as in Rust; its `Drop` glue runs as for the written
//! `return None;`.

use super::*;

/// The name the caller's desugaring binds the `Some` local to; no source can spell it.
const OPTION_SLOT: &str = "<option some>";
/// The `None` a desugaring returns (`?`, a forwarded `Option`): no source binding or const
/// named `None` can capture it.
pub(in crate::v2::lower) const OPTION_NONE: &str = "<option none>";

impl TreeLowerer<'_> {
    /// The `Some` type of `e` if it calls an inline helper declared `-> Option<T>`
    /// (`self.pick(..)`, or `pick(..)` for a module helper). A tree of the same name is the
    /// tree.
    pub(in crate::v2::lower) fn option_helper_some_type(
        &self,
        e: &V2Expr,
    ) -> Result<Option<ValueType>> {
        let Some((module, decl, is_local)) = self.option_helper_decl(e) else {
            return Ok(None);
        };
        let Some(V2Type::Option(inner)) = &decl.return_type else {
            return Ok(None);
        };
        self.env
            .resolve_value_type(inner, module, is_local, decl.span)
            .map(Some)
    }

    /// The helper `e` calls, if it is a helper declared `-> Option<..>`.
    fn option_helper_decl(&self, e: &V2Expr) -> Option<(&str, &FnDecl, bool)> {
        let name = match e {
            V2Expr::MethodCall {
                receiver,
                method,
                type_args,
                ..
            } if type_args.is_empty()
                && !is_self_builtin_method(method)
                && self.is_self_receiver_expr(receiver) =>
            {
                method
            }
            V2Expr::Call {
                callee, type_args, ..
            } if type_args.is_empty() => match callee.as_ref() {
                V2Expr::Ident(_, n) if self.lookup_var(n).is_none() => n,
                _ => return None,
            },
            _ => return None,
        };
        if self.env.trees.contains_key(name.as_str())
            || self.env.lifecycle_trees.contains_key(name.as_str())
        {
            return None;
        }
        self.env
            .lookup_fn_ref(&self.owner_module, name, self.in_object_scope)
            .filter(|(_, decl, _)| matches!(decl.return_type, Some(V2Type::Option(_))))
    }

    /// Refuses a `-> Option<T>` helper's call that `stmt` itself (not its nested blocks, which
    /// lower as statements of their own) uses as a plain value or condition. The call may be
    /// an `if let` / `let .. else` scrutinee, a `?` operand, an adapter's receiver, a
    /// discarded statement, or (in a helper returning `Option`) a returned value.
    pub(in crate::v2::lower) fn check_bare_option_helpers(&self, stmt: &V2Stmt) -> Result<()> {
        let (exprs, root_ok): (Vec<&V2Expr>, bool) = match stmt {
            V2Stmt::LetSome { init, .. } | V2Stmt::IfLetSome { init, .. } => (vec![init], true),
            V2Stmt::Expr { expr, .. } => (vec![expr], true),
            V2Stmt::Return { value: Some(v), .. } => (vec![v], self.option_try_returns_none()),
            // `let _ = self.pick(..);` discards it.
            V2Stmt::Let {
                init, name, tuple, ..
            } => (vec![init], name == "_" && tuple.is_none()),
            V2Stmt::Assign { target, value, .. } => (vec![target, value], false),
            V2Stmt::While { cond, .. } | V2Stmt::If { cond, .. } => (vec![cond], false),
            V2Stmt::Match { scrutinee, .. } => (vec![scrutinee], false),
            // A loop's range or iterator, a guard's lock: values.
            V2Stmt::ForEach { iter, .. } => (iter.exprs(), false),
            V2Stmt::Guard { init, .. } => (init.exprs(), false),
            _ => return Ok(()),
        };
        exprs
            .into_iter()
            .try_for_each(|e| self.check_bare_option_expr(e, root_ok))
    }

    /// Lowers a statement the compiler made from a checked one (its desugaring), whose own
    /// expressions [`Self::check_bare_option_helpers`] does not check again.
    pub(in crate::v2::lower) fn lower_desugared_stmt(&mut self, stmt: &V2Stmt) -> Result<()> {
        self.desugared_stmt = true;
        self.lower_stmt(stmt)
    }

    fn check_bare_option_expr(&self, e: &V2Expr, ok: bool) -> Result<()> {
        if !ok && let Some((_, decl, _)) = self.option_helper_decl(e) {
            let inner = match &decl.return_type {
                Some(V2Type::Option(inner)) => inner.display_name(),
                _ => String::new(),
            };
            return Err(Error::at(
                e.span(),
                format!(
                    "helper '{}' returns 'Option<{inner}>', not a value or a condition: bind it with 'if let Some(v) = ..' / 'let Some(v) = .. else {{ .. }};', unwrap it with '?' or '.unwrap_or(..)', or test it with '.is_some()' / '.is_none()'",
                    decl.name
                ),
            ));
        }
        let kids: Vec<(&V2Expr, bool)> = match e {
            V2Expr::Try {
                inner,
                assert: false,
                ..
            } => vec![(inner, true)],
            V2Expr::MethodCall {
                receiver,
                method,
                args,
                ..
            } => {
                let adapter = OPTION_ADAPTERS.contains(&method.as_str());
                std::iter::once((&**receiver, adapter))
                    .chain(args.iter().map(|a| (&a.value, false)))
                    .collect()
            }
            V2Expr::Call { callee, args, .. } => std::iter::once((&**callee, false))
                .chain(args.iter().map(|a| (&a.value, false)))
                .collect(),
            V2Expr::Tuple(_, items) | V2Expr::Array(_, items) => {
                items.iter().map(|i| (i, false)).collect()
            }
            V2Expr::Field { base, .. } => vec![(base, false)],
            V2Expr::Index { base, index, .. } => vec![(base, false), (index, false)],
            V2Expr::Deref { inner, .. }
            | V2Expr::MutRef { inner, .. }
            | V2Expr::Unary { inner, .. }
            | V2Expr::Try { inner, .. } => vec![(inner, false)],
            // `unsafe { .. }` keeps its operand's place.
            V2Expr::Unsafe { inner, .. } => vec![(inner, ok)],
            V2Expr::Binary { lhs, rhs, .. } => vec![(lhs, false), (rhs, false)],
            V2Expr::If {
                cond,
                then_value,
                else_value,
                ..
            // An arm's value stands where the whole expression does.
            } => vec![(cond, false), (then_value, ok), (else_value, ok)],
            V2Expr::Match {
                scrutinee, arms, ..
            } => std::iter::once((&**scrutinee, false))
                .chain(arms.iter().map(|a| (&a.value, ok)))
                .collect(),
            // Statement bodies lower (and are checked) as statements.
            V2Expr::Block { .. } | V2Expr::Closure { .. } => Vec::new(),
            V2Expr::Int(..)
            | V2Expr::Bool(..)
            | V2Expr::Str(..)
            | V2Expr::Ident(..)
            | V2Expr::Path(..) => Vec::new(),
        };
        kids.into_iter()
            .try_for_each(|(k, ok)| self.check_bare_option_expr(k, ok))
    }

    /// Runs `lower` with a fresh local of type `ty` waiting for the next `-> Option<T>` helper
    /// inlined (the call `lower` tests first), bound as [`OPTION_SLOT`] in the current scope.
    /// The local, which holds the value on the helper's `Some` exit.
    pub(in crate::v2::lower) fn with_option_slot(
        &mut self,
        ty: &ValueType,
        lower: impl FnOnce(&mut Self) -> Result<()>,
    ) -> Result<String> {
        let slot = self.fresh("opt_some");
        self.emit_decl(&slot);
        self.bind_var(
            OPTION_SLOT.to_owned(),
            Binding::Local {
                air_name: slot.clone(),
                ty: ty.clone(),
            },
        );
        let outer = self.pending_option_slot.replace(slot.clone());
        let r = lower(self);
        let left = std::mem::replace(&mut self.pending_option_slot, outer);
        r?;
        debug_assert!(left.is_none(), "the Option helper took its slot");
        Ok(slot)
    }

    /// `if let Some(name) = <helper call> { then } else { else }`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn lower_if_let_option_helper(
        &mut self,
        span: Span,
        name: &str,
        ty_ann: Option<&V2Type>,
        init: &V2Expr,
        ty: ValueType,
        then_body: &[V2Stmt],
        else_body: &[V2Stmt],
    ) -> Result<()> {
        let ty = self.some_binding_type("if let", span, name, ty_ann, ty)?;
        // `name` names the `Some` local itself unless the call's arguments or the `else` arm
        // can read an outer `name`, which the binding would shadow there: then it is a copy.
        let shadows = expr_names(init, name) || stmts_name(else_body, name);
        if !shadows {
            self.push_scope(ScopeFrame::block());
            let r = self.with_option_slot(&ty, |c| {
                c.bind_var(
                    name.to_owned(),
                    Binding::Local {
                        air_name: c
                            .pending_option_slot
                            .clone()
                            .expect("with_option_slot sets the slot"),
                        ty: ty.clone(),
                    },
                );
                c.lower_desugared_stmt(&V2Stmt::If {
                    span,
                    cond: init.clone(),
                    then_body: then_body.to_vec(),
                    else_body: else_body.to_vec(),
                })
            });
            let p = self.pop_scope_and_run_cleanups();
            return r.map(|_| ()).and(p);
        }
        let mut then = Vec::with_capacity(then_body.len() + 1);
        then.push(V2Stmt::Let {
            span,
            name: name.to_owned(),
            tuple: None,
            ty: None,
            init: V2Expr::Ident(span, OPTION_SLOT.to_owned()),
            slot: None,
            temp: None,
            is_mut: false,
        });
        then.extend_from_slice(then_body);
        self.push_scope(ScopeFrame::block());
        let r = self.with_option_slot(&ty, |c| {
            c.lower_desugared_stmt(&V2Stmt::If {
                span,
                cond: init.clone(),
                then_body: then,
                else_body: else_body.to_vec(),
            })
        });
        let p = self.pop_scope_and_run_cleanups();
        r.and(p)
    }

    /// `<helper call>?` in a value position: `if !<call> { return None; }`, the value the
    /// `Some` local. Refused where the innermost function does not return `Option`.
    pub(in crate::v2::lower) fn lower_option_helper_try(
        &mut self,
        span: Span,
        call: &V2Expr,
        ty: ValueType,
    ) -> Result<(String, ValueType)> {
        self.check_option_try(span, &ty)?;
        let not_some = V2Expr::Unary {
            span,
            op: V2UnaryOp::Not,
            inner: Box::new(call.clone()),
        };
        let slot = self.with_option_slot(&ty, |c| {
            c.lower_desugared_stmt(&V2Stmt::If {
                span,
                cond: not_some,
                then_body: vec![V2Stmt::Return {
                    span,
                    value: Some(V2Expr::Ident(span, OPTION_NONE.to_owned())),
                    bare_error: false,
                }],
                else_body: Vec::new(),
            })
        })?;
        Ok((slot, ty))
    }

    /// Refuses `?` on an `Option<ty>` outside a function returning `Option`, as Rust does.
    pub(super) fn check_option_try(&self, span: Span, ty: &ValueType) -> Result<()> {
        self.check_option_try_of(span, &self.env.display_value_type(ty))
    }

    /// [`Self::check_option_try`] of an `Option<inner>` named by its display (`MutexGuard`).
    pub(super) fn check_option_try_of(&self, span: Span, inner: &str) -> Result<()> {
        if self.option_try_returns_none() {
            return Ok(());
        }
        if self.inline_call_stack.is_empty() && self.option_tree() {
            // A tree body's `?` on a tree call takes the error exit (corpus trees rely on it),
            // so `?` on a helper's `Option` there would read two ways: refuse it for now.
            return Err(Error::at(
                span,
                format!(
                    "'?' on a helper's 'Option<{inner}>' is not supported in a tree body (a tree's '?' takes the error exit): write 'let Some(v) = .. else {{ return None; }};'"
                ),
            ));
        }
        Err(Error::at(
            span,
            format!(
                "cannot use '?' on 'Option<{inner}>' in a function that returns '{}': declare the function '-> Option<..>', or bind the value with 'let Some(v) = .. else {{ .. }};'",
                self.innermost_return_display()
            ),
        ))
    }

    /// Whether the tree (outside any helper) returns an `Option` or a tuple.
    fn option_tree(&self) -> bool {
        self.tuple_return.is_some() || self.value_return.as_ref().is_some_and(|abi| abi.option)
    }

    /// Whether `?` on a built-in's `Option` (`try_get()?`) takes the error exit: in a tree
    /// body that returns neither an `Option` nor a tuple, as a tree's `?` does. In a helper,
    /// or such a tree, it follows [`Self::check_option_try`].
    pub(super) fn option_try_is_error_exit(&self) -> bool {
        self.inline_call_stack.is_empty() && !self.option_tree()
    }

    /// How the innermost function (a helper, else the tree) declares its return, for
    /// diagnostics: `bool`, `i16`, `()`.
    fn innermost_return_display(&self) -> String {
        if let Some(fqn) = self.inline_call_stack.last() {
            let (kind, rest) = fqn.split_once("::").unwrap_or(("mod", fqn));
            let (module, name) = rest.rsplit_once("::").unwrap_or(("", rest));
            return self
                .env
                .lookup_fn(module, name, kind == "local")
                .and_then(|(_, decl, _)| decl.return_type)
                .map_or_else(|| "()".to_owned(), |t| t.display_name());
        }
        match (&self.value_return, self.return_mode) {
            (Some(abi), _) => self.env.display_value_type(&abi.ty),
            (None, TreeReturnMode::Void) => "()".to_owned(),
            (None, _) => "bool".to_owned(),
        }
    }

    /// `return <value>;` in a helper returning `Option<T>` whose `Some` local is `slot`: the
    /// `bool` the helper then returns (`Some(v)` stores `v` first and is `true`, `None` is
    /// `false`), or `None` when every arm of a returned `if` / `match` (or an `Option` call's
    /// `if let`) has returned already.
    pub(in crate::v2::lower) fn lower_option_helper_return(
        &mut self,
        span: Span,
        value: Option<&V2Expr>,
        slot: &str,
        ty: &ValueType,
    ) -> Result<Option<V2Expr>> {
        let what = || {
            format!(
                "a helper returning 'Option<{}>' returns 'Some(value)' or 'None'",
                self.env.display_value_type(ty)
            )
        };
        let Some(value) = value else {
            return Err(Error::at(span, what()));
        };
        match value {
            V2Expr::Ident(at, n)
                if n == OPTION_NONE
                    || (n == "None"
                        && self.lookup_var(n).is_none()
                        && self.const_item(n).is_none()) =>
            {
                Ok(Some(V2Expr::Bool(*at, false)))
            }
            V2Expr::Call {
                span: at,
                callee,
                type_args,
                args,
            } if type_args.is_empty()
                && matches!(callee.as_ref(), V2Expr::Ident(_, s) if s == "Some")
                && self.option_literal_in(value).is_some() =>
            {
                let [arg] = args.as_slice() else {
                    return Err(Error::at(*at, "'Some(..)' takes one value"));
                };
                let (air, val_ty) = self.lower_value_expr(&arg.value)?;
                if !types_compatible_for_assign(ty, &val_ty) {
                    return Err(Error::at(
                        arg.span,
                        format!(
                            "a helper returning 'Option<{}>' cannot return 'Some' of a '{}'",
                            self.env.display_value_type(ty),
                            self.env.display_value_type(&val_ty)
                        ),
                    ));
                }
                self.emit_store(slot, ":=", &air);
                Ok(Some(V2Expr::Bool(*at, true)))
            }
            V2Expr::If { .. } | V2Expr::Match { .. }
                if self.try_lower_arm_returns(span, value, true, true)? =>
            {
                Ok(None)
            }
            // `return self.other(..);` of another `Option`: its `Some` value or `None`.
            call if self.option_helper_some_type(call)?.is_some()
                || self.returns_option_value(call)? =>
            {
                let some = "<option return>";
                self.lower_desugared_stmt(&V2Stmt::IfLetSome {
                    span,
                    name: some.to_owned(),
                    tuple: None,
                    ty: None,
                    init: call.clone(),
                    then_body: vec![V2Stmt::Return {
                        span,
                        value: Some(V2Expr::Call {
                            span,
                            callee: Box::new(V2Expr::Ident(span, "Some".to_owned())),
                            type_args: Vec::new(),
                            args: vec![CallArg {
                                span,
                                value: V2Expr::Ident(span, some.to_owned()),
                            }],
                        }),
                        bare_error: false,
                    }],
                    else_body: vec![V2Stmt::Return {
                        span,
                        value: Some(V2Expr::Ident(span, OPTION_NONE.to_owned())),
                        bare_error: false,
                    }],
                })?;
                Ok(None)
            }
            other => Err(Error::at(
                other.span(),
                format!("{}, not a bare value: write 'Some(..)'", what()),
            )),
        }
    }
}

/// Whether `e` names `name`, closures and diverging blocks included (an argument's
/// `.unwrap_or_else(|| name)` reads it while the call runs).
fn expr_names(e: &V2Expr, name: &str) -> bool {
    let mut found = false;
    crate::v2::specialize::visit_expr(e, &mut |x| match x {
        V2Expr::Ident(_, n) => found |= n == name,
        V2Expr::Block { body, .. } | V2Expr::Closure { body, .. } => {
            found |= stmts_name(body, name)
        }
        _ => {}
    });
    found
}

/// Whether `stmts` name `name`, nested bodies, blocks and closures included.
fn stmts_name(stmts: &[V2Stmt], name: &str) -> bool {
    stmts.iter().any(|s| {
        crate::v2::cursor::mentions(s, name)
            || crate::v2::specialize::stmt_exprs(s)
                .into_iter()
                .any(|e| expr_names(e, name))
            || crate::v2::specialize::stmt_bodies(s)
                .into_iter()
                .any(|b| stmts_name(b, name))
    })
}
