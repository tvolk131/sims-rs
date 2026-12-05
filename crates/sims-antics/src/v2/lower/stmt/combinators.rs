//! The object iterators' combinators: `for p in ITER.take(n)`, `ITER.find(|p| ..)` (in
//! `let Some(x) = .. else { .. };` and `if let Some(x) = ..`) and `ITER.any(|p| ..)` (an
//! `if` test or a `let` value), each lowered as the loop over `ITER` it is.

use super::*;

/// The object iterator `e` names as an expression: `self.parts()`, `lot.sims()`,
/// `lot.objects()`, `objects_by_guid(GUID)` or `objects_of::<T>()`, each optionally
/// `.take(n)`.
pub(in crate::v2::lower) fn object_iter_of(e: &V2Expr) -> Option<ForEachIter> {
    match e {
        V2Expr::MethodCall {
            receiver,
            method,
            type_args,
            args,
            ..
        } if type_args.is_empty() => match (receiver.as_ref(), method.as_str(), args.as_slice()) {
            (V2Expr::Ident(_, r), "parts", []) if r == "self" => Some(ForEachIter::SelfParts),
            (V2Expr::Ident(_, r), "sims", []) if r == "lot" => Some(ForEachIter::LotSims),
            (V2Expr::Ident(_, r), "objects", []) if r == "lot" => Some(ForEachIter::LotObjects),
            (inner, "take", [n]) => {
                let inner = object_iter_of(inner)?;
                if matches!(inner, ForEachIter::Take { .. }) {
                    return None;
                }
                Some(ForEachIter::Take {
                    inner: Box::new(inner),
                    count: n.value.clone(),
                })
            }
            _ => None,
        },
        V2Expr::Call {
            callee,
            type_args,
            args,
            ..
        } => match (callee.as_ref(), type_args.as_slice(), args.as_slice()) {
            (V2Expr::Ident(_, f), [], [g]) if f == "objects_by_guid" => {
                Some(ForEachIter::ObjectsByGuid(g.value.clone()))
            }
            (V2Expr::Ident(span, f), [V2Type::Named(t)], []) if f == "objects_of" => {
                Some(ForEachIter::ObjectsOf {
                    span: *span,
                    object_type: t.clone(),
                })
            }
            _ => None,
        },
        _ => None,
    }
}

/// Where an object iterator's combinator stands where the compiler does not lower it: what
/// to write instead.
pub(in crate::v2::lower) fn iter_combinator_misuse(e: &V2Expr) -> Option<&'static str> {
    let V2Expr::MethodCall {
        receiver, method, ..
    } = e
    else {
        return None;
    };
    object_iter_of(receiver)?;
    Some(match method.as_str() {
        "find" => {
            "'.find(|p| ..)' is the first object passing its test, if any: bind it with 'let Some(x) = ...find(..) else { .. };' or 'if let Some(x) = ...find(..) { .. }'"
        }
        "any" => {
            "'.any(|p| ..)' is an 'if' test ('if objs.any(|p| ..) { .. }', or its negation), a 'let' value ('let b = objs.any(|p| ..);') or a function's result ('return objs.any(|p| ..);', or its tail)"
        }
        "take" => "'.take(n)' bounds a 'for' loop, a '.find(..)' or an '.any(..)'",
        _ => return None,
    })
}

/// `ITER.method(|p| test)` for a combinator `method` on an object iterator: the iterator,
/// the closure's parameter and its test.
pub(super) fn iter_combinator<'e>(
    e: &'e V2Expr,
    method: &str,
) -> Option<(ForEachIter, &'e str, &'e V2Expr)> {
    let V2Expr::MethodCall {
        receiver,
        method: m,
        type_args,
        args,
        ..
    } = e
    else {
        return None;
    };
    if m != method || !type_args.is_empty() {
        return None;
    }
    let iter = object_iter_of(receiver)?;
    let [arg] = args.as_slice() else {
        return None;
    };
    let V2Expr::Closure { param, body, .. } = &arg.value else {
        return None;
    };
    let test = match body.as_slice() {
        [V2Stmt::Expr { expr, .. }]
        | [
            V2Stmt::Return {
                value: Some(expr), ..
            },
        ] => expr,
        _ => return None,
    };
    Some((iter, param.as_str(), test))
}

/// The hidden local `what` of the statement at `span` (its `.air` local is named from it).
fn hidden(what: &str, span: Span) -> String {
    format!("__iter_{what}_{}_{}", span.line, span.column)
}

impl<'a> TreeLowerer<'a> {
    /// `for binding in inner.take(count) { body }`: `inner`'s loop with a counter of its own,
    /// tested before each pass's body (`if k >= count { break; } k += 1;`), so a `continue`
    /// counts its pass too. `count` is read on each pass, so it must not change in the loop:
    /// a literal, a constant, or a binding the body does not write.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::v2::lower) fn lower_take_for(
        &mut self,
        span: Span,
        binding: &str,
        inner: &ForEachIter,
        count: &V2Expr,
        body: &[V2Stmt],
        else_body: Option<&[V2Stmt]>,
        label: Option<&String>,
    ) -> Result<()> {
        if else_body.is_some() {
            return Err(Error::at(
                span,
                "'for ... else' does not take '.take(n)': the loop may stop before the iterator ends",
            ));
        }
        let steady = match count {
            V2Expr::Int(..) | V2Expr::Path(..) => true,
            V2Expr::Ident(_, n) => !self.stmts_write_ident(body, n)?,
            _ => false,
        };
        if !steady {
            return Err(Error::at(
                count.span(),
                "'.take(n)' counts to a literal, a constant, or a binding the loop does not write",
            ));
        }
        let counter = hidden("take", span);
        let k = || V2Expr::Ident(span, counter.clone());
        let mut looped = Vec::with_capacity(body.len() + 2);
        looped.push(V2Stmt::If {
            span,
            cond: V2Expr::Binary {
                span,
                lhs: Box::new(k()),
                op: V2BinOp::Ge,
                rhs: Box::new(count.clone()),
            },
            then_body: vec![V2Stmt::Break { span, label: None }],
            else_body: Vec::new(),
        });
        looped.push(V2Stmt::Assign {
            span,
            target: k(),
            op: V2AssignOp::Add,
            value: V2Expr::Int(span, 1),
            pad4: None,
        });
        looped.extend(body.iter().cloned());
        self.lower_block(&[
            V2Stmt::Let {
                span,
                name: counter.clone(),
                ty: Some(V2Type::I16),
                init: V2Expr::Int(span, 0),
                slot: None,
            },
            V2Stmt::ForEach {
                span,
                binding: binding.to_owned(),
                iter: inner.clone(),
                cancel_on_abort: false,
                body: looped,
                else_body: None,
                label: label.cloned(),
            },
        ])
    }

    /// The loop of `ITER.any(|param| test)` / `ITER.find(..)` at `span`: `hit` (a hidden
    /// `bool` local) is set and the loop left at the first object passing `test`, which
    /// `found` (a hidden local of the iterator's binding type, for `.find`) then holds.
    fn lower_search(
        &mut self,
        span: Span,
        iter: &ForEachIter,
        param: &str,
        test: &V2Expr,
        found: Option<&str>,
    ) -> Result<String> {
        let hit = hidden("hit", span);
        self.lower_stmt(&V2Stmt::Let {
            span,
            name: hit.clone(),
            ty: Some(V2Type::Bool),
            init: V2Expr::Bool(span, false),
            slot: None,
        })?;
        let mut then_body = Vec::with_capacity(3);
        if let Some(found) = found {
            let ty = self.object_iter_value_type(iter)?;
            let air_name = self.local_air_name(found, None, span)?;
            self.line(format!("let {air_name};"));
            self.bind_var(found.to_owned(), Binding::Local { air_name, ty });
            then_body.push(V2Stmt::Assign {
                span,
                target: V2Expr::Ident(span, found.to_owned()),
                op: V2AssignOp::Set,
                value: V2Expr::Ident(span, param.to_owned()),
                pad4: None,
            });
        }
        then_body.push(V2Stmt::Assign {
            span,
            target: V2Expr::Ident(span, hit.clone()),
            op: V2AssignOp::Set,
            value: V2Expr::Bool(span, true),
            pad4: None,
        });
        then_body.push(V2Stmt::Break { span, label: None });
        let stmt = V2Stmt::ForEach {
            span,
            binding: param.to_owned(),
            iter: iter.clone(),
            cancel_on_abort: false,
            body: vec![V2Stmt::If {
                span,
                cond: test.clone(),
                then_body,
                else_body: Vec::new(),
            }],
            else_body: None,
            label: None,
        };
        self.lower_stmt(&stmt)?;
        Ok(hit)
    }

    /// The type of the objects `iter` yields (its loop binding's).
    fn object_iter_value_type(&self, iter: &ForEachIter) -> Result<ValueType> {
        Ok(match iter.base() {
            ForEachIter::ObjectsOf { span, object_type } => {
                let schema = self
                    .env
                    .lookup_object_schema(&self.owner_module, object_type, self.in_object_scope)
                    .ok_or_else(|| {
                        Error::at(
                            *span,
                            format!(
                                "unknown object type '{object_type}' in 'objects_of::<{object_type}>()' (import it with 'use ...::{object_type};')"
                            ),
                        )
                    })?;
                ValueType::ObjectRef(schema.canonical_key.clone())
            }
            ForEachIter::SelfParts => ValueType::ObjectRef(self.env.self_object_key.clone()),
            _ => ValueType::ObjectId,
        })
    }

    /// `let Some(name) = ITER.find(|p| test) else { else_body };`: the search, then
    /// `if !hit { else_body }` (which diverges), and `name` is the object found from here on.
    pub(in crate::v2::lower) fn lower_find_let_else(
        &mut self,
        span: Span,
        name: &str,
        (iter, param, test): (ForEachIter, &str, &V2Expr),
        else_body: &[V2Stmt],
    ) -> Result<()> {
        if !stmts_unconditionally_diverge(
            else_body,
            self.env,
            &self.owner_module,
            self.in_object_scope,
        ) {
            return Err(Error::at(
                span,
                format!(
                    "'let Some({name}) = ... else {{ ... }}' else-block must diverge (end with return, break, or continue)"
                ),
            ));
        }
        let found = hidden("found", span);
        let hit = self.lower_search(span, &iter, param, test, Some(&found))?;
        self.lower_stmt(&V2Stmt::If {
            span,
            cond: V2Expr::Unary {
                span,
                op: V2UnaryOp::Not,
                inner: Box::new(V2Expr::Ident(span, hit)),
            },
            then_body: else_body.to_vec(),
            else_body: Vec::new(),
        })?;
        if name != "_" {
            let binding = self
                .lookup_var(&found)
                .cloned()
                .expect("the search binds its object");
            self.bind_var(name.to_owned(), binding);
        }
        Ok(())
    }

    /// `if let Some(name) = ITER.find(|p| test) { then_body } else { else_body }`: the search,
    /// then `if hit { let name = found; then_body } else { else_body }`.
    pub(in crate::v2::lower) fn lower_find_if_let(
        &mut self,
        span: Span,
        name: &str,
        (iter, param, test): (ForEachIter, &str, &V2Expr),
        then_body: &[V2Stmt],
        else_body: &[V2Stmt],
    ) -> Result<()> {
        self.push_scope(ScopeFrame::block());
        let found = hidden("found", span);
        let r = self
            .lower_search(span, &iter, param, test, Some(&found))
            .and_then(|hit| {
                let mut then_stmts = Vec::with_capacity(then_body.len() + 1);
                if name != "_" {
                    then_stmts.push(V2Stmt::Let {
                        span,
                        name: name.to_owned(),
                        ty: None,
                        init: V2Expr::Ident(span, found.clone()),
                        slot: None,
                    });
                }
                then_stmts.extend(then_body.iter().cloned());
                self.lower_stmt(&V2Stmt::If {
                    span,
                    cond: V2Expr::Ident(span, hit),
                    then_body: then_stmts,
                    else_body: else_body.to_vec(),
                })
            });
        let p = self.pop_scope_and_run_cleanups();
        r.and(p)
    }

    /// `if [!]ITER.any(|p| test) { then_body } else { else_body }`: the search, then the `if`
    /// on its `hit`.
    pub(in crate::v2::lower) fn lower_any_if(
        &mut self,
        span: Span,
        negated: bool,
        (iter, param, test): (ForEachIter, &str, &V2Expr),
        then_body: &[V2Stmt],
        else_body: &[V2Stmt],
    ) -> Result<()> {
        self.push_scope(ScopeFrame::block());
        let r = self
            .lower_search(span, &iter, param, test, None)
            .and_then(|hit| {
                let hit = V2Expr::Ident(span, hit);
                self.lower_stmt(&V2Stmt::If {
                    span,
                    cond: if negated {
                        V2Expr::Unary {
                            span,
                            op: V2UnaryOp::Not,
                            inner: Box::new(hit),
                        }
                    } else {
                        hit
                    },
                    then_body: then_body.to_vec(),
                    else_body: else_body.to_vec(),
                })
            });
        let p = self.pop_scope_and_run_cleanups();
        r.and(p)
    }

    /// `return ITER.any(|p| test);` (or a tail `ITER.any(..)`; negated with `!`): the loop
    /// returns as soon as an object passes, and the tree returns the other value after it, as
    /// `for p in ITER { if test { return true; } } false` does. No hidden local: the same
    /// nodes as that loop.
    pub(in crate::v2::lower) fn lower_any_return(
        &mut self,
        span: Span,
        negated: bool,
        (iter, param, test): (ForEachIter, &str, &V2Expr),
    ) -> Result<()> {
        let ret = |value: bool| V2Stmt::Return {
            span,
            value: Some(V2Expr::Bool(span, value)),
            bare_error: false,
        };
        self.lower_stmt(&V2Stmt::ForEach {
            span,
            binding: param.to_owned(),
            iter,
            cancel_on_abort: false,
            body: vec![V2Stmt::If {
                span,
                cond: test.clone(),
                then_body: vec![ret(!negated)],
                else_body: Vec::new(),
            }],
            else_body: None,
            label: None,
        })?;
        self.lower_stmt(&ret(negated))
    }

    /// `let name = ITER.any(|p| test);`: the search, and `name` is its `hit` from here on.
    pub(in crate::v2::lower) fn lower_any_let(
        &mut self,
        span: Span,
        name: &str,
        search: (ForEachIter, &str, &V2Expr),
    ) -> Result<()> {
        let (iter, param, test) = search;
        let hit = self.lower_search(span, &iter, param, test, None)?;
        if name != "_" {
            let binding = self
                .lookup_var(&hit)
                .cloned()
                .expect("the search binds its result");
            self.bind_var(name.to_owned(), binding);
        }
        Ok(())
    }
}
