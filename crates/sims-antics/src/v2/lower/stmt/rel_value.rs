//! Value forms of `Rel`'s out-parameter terminals (v3.3 Wave 7B-1). Each binds the read straight
//! into its own local, as the out-parameter form the statement stands for:
//!
//! - `let [mut] x[: T] = Rel::..().get();` is `let [mut] x: T; Rel::..().get(&mut x);`
//!   (`T` defaults to `i16`), and `x = Rel::..().get();` on an `i16` local is
//!   `Rel::..().get(&mut x);`.
//! - `let x[: T] = Rel::..().try_get()?;` is `let x: T; Rel::..().try_get(&mut x)?;` (the error
//!   exit), or, in a helper returning `Option`, `let x: T; if !Rel::..().try_get(&mut x) {
//!   return None; }`: `?` on an `Option` there returns `None`, as `try_lock()?` does.
//! - `let Some(x[: T]) = Rel::..().try_get() else { B };` is
//!   `let x: T; if !Rel::..().try_get(&mut x) { B }` (`B` diverges, as `let .. else` asks).
//! - `if let Some(x[: T]) = Rel::..().try_get() { A } else { B }` is the same, scoped to the
//!   statement: `{ let x: T; if Rel::..().try_get(&mut x) { A } else { B } }`.
//!
//! The Relationship node writes the word only when it reads a row (`try_get`) or always
//! (`get`, which makes a missing row), so the binding holds the read wherever it is in scope:
//! no scratch local, and the same nodes as the written-out form.
//!
//! In Rust the relationship's arguments, and a `let .. else` / `if let .. else` arm, see the
//! name's earlier binding, not the new one. The out-parameter form binds it first, so `get()`
//! keeps its scratch-local lowering when the arguments name it, and the `try_get()` forms, which
//! have no other lowering, are refused then.
//! `Rel::legacy()` writes into a parameter and keeps its explicit `&mut param[N]` form.

use super::*;
use crate::v2::analysis::ast_walk::{mentions_ident, names_anywhere};

impl TreeLowerer<'_> {
    /// The statements a `Rel` value form stands for, or `None` when `stmt` is none.
    pub(super) fn rewrite_rel_value_form(&self, stmt: &V2Stmt) -> Result<Option<Vec<V2Stmt>>> {
        Ok(Some(match stmt {
            V2Stmt::Let {
                span,
                name,
                tuple: None,
                ty,
                init,
                slot,
                temp: None,
                is_mut,
            } if name != "_" => {
                let (call, try_span) = match init {
                    V2Expr::Try {
                        span,
                        inner,
                        assert: false,
                    } => match self.rel_out_call(inner, "try_get") {
                        Some(call) => (call, Some(*span)),
                        None => return Ok(None),
                    },
                    _ => match self.rel_out_call(init, "get") {
                        Some(call) => (call, None),
                        None => return Ok(None),
                    },
                };
                if mentions_ident(init, name).is_some() {
                    // `get()` keeps its scratch-local value lowering; `try_get()` has none.
                    return match try_span {
                        None => Ok(None),
                        Some(_) => Err(shadow_error(*span, name, "the relationship's arguments")),
                    };
                }
                let read = with_out_arg(call, name);
                let read = match try_span {
                    // `try_get()` returns an `Option`: in a function returning one, `?`
                    // returns `None` (as `try_lock()?` does, v3.3 Wave 7A-1).
                    Some(span) if self.option_try_returns_none() => V2Stmt::If {
                        span,
                        cond: V2Expr::Unary {
                            span,
                            op: V2UnaryOp::Not,
                            inner: Box::new(read),
                        },
                        then_body: vec![V2Stmt::Return {
                            span,
                            value: Some(V2Expr::Ident(span, OPTION_NONE.to_owned())),
                            bare_error: false,
                        }],
                        else_body: Vec::new(),
                    },
                    // Elsewhere the error exit, as `try_get(&mut x)?` takes.
                    Some(span) => V2Stmt::Expr {
                        span,
                        expr: V2Expr::Try {
                            span,
                            inner: Box::new(read),
                            assert: false,
                        },
                    },
                    None => V2Stmt::Expr {
                        span: *span,
                        expr: read,
                    },
                };
                vec![uninit(*span, name, ty.as_ref(), *slot, *is_mut), read]
            }
            V2Stmt::Assign {
                span,
                target: V2Expr::Ident(_, name),
                op: V2AssignOp::Set,
                value,
                pad4: None,
            } => {
                let Some(call) = self.rel_out_call(value, "get") else {
                    return Ok(None);
                };
                // A plain `i16` local the arguments do not read; any other place keeps the
                // assignment's own rules (a scratch local, then the store).
                if !matches!(
                    self.lookup_var(name),
                    Some(Binding::Local {
                        ty: ValueType::I16,
                        ..
                    })
                ) || mentions_ident(value, name).is_some()
                {
                    return Ok(None);
                }
                vec![V2Stmt::Expr {
                    span: *span,
                    expr: with_out_arg(call, name),
                }]
            }
            V2Stmt::LetSome {
                span,
                name,
                tuple: None,
                ty,
                init,
                else_body,
            } => {
                let Some(call) = self.rel_out_call(init, "try_get") else {
                    return Ok(None);
                };
                if !stmts_unconditionally_diverge(
                    else_body,
                    self.env,
                    &self.owner_module,
                    self.in_object_scope,
                ) {
                    return Err(Error::at(
                        *span,
                        format!(
                            "'let Some({name}) = ... else {{ ... }}' else-block must diverge (end with return, break, or continue)"
                        ),
                    ));
                }
                self.check_unshadowed(*span, name, init, else_body)?;
                vec![
                    uninit(*span, name, ty.as_ref(), None, false),
                    V2Stmt::If {
                        span: *span,
                        cond: V2Expr::Unary {
                            span: *span,
                            op: V2UnaryOp::Not,
                            inner: Box::new(with_out_arg(call, name)),
                        },
                        then_body: else_body.clone(),
                        else_body: Vec::new(),
                    },
                ]
            }
            V2Stmt::IfLetSome {
                span,
                name,
                tuple: None,
                ty,
                init,
                then_body,
                else_body,
            } => {
                let Some(call) = self.rel_out_call(init, "try_get") else {
                    return Ok(None);
                };
                self.check_unshadowed(*span, name, init, else_body)?;
                // An `unsafe { }` block only scopes its statements: the binding ends with the
                // `if`, as the pattern's does.
                vec![V2Stmt::Block {
                    span: *span,
                    label: String::new(),
                    body: vec![
                        uninit(*span, name, ty.as_ref(), None, false),
                        V2Stmt::If {
                            span: *span,
                            cond: with_out_arg(call, name),
                            then_body: then_body.clone(),
                            else_body: else_body.clone(),
                        },
                    ],
                    is_unsafe: true,
                }]
            }
            _ => return Ok(None),
        }))
    }

    /// `expr` when it is a `Rel` chain ending in `.<terminal>()` with no argument, outside
    /// `Rel::legacy()`.
    fn rel_out_call<'e>(&self, expr: &'e V2Expr, terminal: &str) -> Option<&'e V2Expr> {
        let chain = self.extract_unshadowed_builder(expr)?;
        (chain.noun == "Rel"
            && chain.terminal == terminal
            && chain.terminal_args.is_empty()
            && chain.terminal_type_args.is_empty()
            && !chain.modifiers.iter().any(|(m, ..)| *m == "legacy"))
        .then_some(expr)
    }

    /// Refuses a `try_get()` pattern whose relationship arguments or `else` arm name the
    /// binding: they would see the new local, which the out-parameter form binds first.
    fn check_unshadowed(
        &self,
        span: Span,
        name: &str,
        init: &V2Expr,
        else_body: &[V2Stmt],
    ) -> Result<()> {
        if mentions_ident(init, name).is_some() {
            return Err(shadow_error(span, name, "the relationship's arguments"));
        }
        if names_anywhere(else_body, name) {
            return Err(shadow_error(span, name, "the 'else' arm"));
        }
        Ok(())
    }
}

fn shadow_error(span: Span, name: &str, what: &str) -> Error {
    Error::at(
        span,
        format!(
            "'Rel::..().try_get()' binds '{name}' before the read, so {what} would see the new '{name}', not the earlier one: name the binding differently"
        ),
    )
}

/// `let [mut] name: T;` (`T` defaults to `i16`).
fn uninit(span: Span, name: &str, ty: Option<&V2Type>, slot: Option<u8>, is_mut: bool) -> V2Stmt {
    V2Stmt::LetUninit {
        span,
        name: name.to_owned(),
        ty: ty.cloned().unwrap_or(V2Type::I16),
        slot,
        param: None,
        temp: None,
        is_mut,
    }
}

/// `call` (a method call with no argument) with the one argument `&mut name`.
fn with_out_arg(call: &V2Expr, name: &str) -> V2Expr {
    let mut call = call.clone();
    if let V2Expr::MethodCall { span, args, .. } = &mut call {
        let span = *span;
        *args = vec![CallArg {
            span,
            value: V2Expr::MutRef {
                span,
                inner: Box::new(V2Expr::Ident(span, name.to_owned())),
            },
        }];
    }
    call
}
