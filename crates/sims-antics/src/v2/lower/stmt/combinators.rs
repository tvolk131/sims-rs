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

/// Whether `e` is an object search `ITER.any(..)` / `ITER.find(..)` (well formed or not): it
/// lowers to the iterator's loop, which steps the cursor.
pub(in crate::v2::lower) fn is_object_search(e: &V2Expr) -> bool {
    matches!(
        e,
        V2Expr::MethodCall { receiver, method, .. }
            if matches!(method.as_str(), "any" | "find") && object_iter_of(receiver).is_some()
    )
}

/// The hidden local (or label) `what` of the statement at `span`. The name starts with a
/// digit, so no source identifier can name it (or be captured by it); its `.air` name is a
/// fresh one built from it.
fn hidden(what: &str, span: Span) -> String {
    format!("0iter_{what}_{}_{}", span.line, span.column)
}

/// What [`retarget_jumps`] did to a loop body.
#[derive(Default)]
struct Retargeted {
    /// A `continue` of the loop became `break 'pass`.
    continued: bool,
    /// A `continue` of the loop in a value block (`let x = if c { 1 } else { continue; };`),
    /// or a `break` of it there, left as written: lowering cannot run the count first.
    value_jump: Option<(Span, bool)>,
}

/// Whether `body` holds a `continue` (`breaks`: or a `break`) of the loop it is the body of:
/// unlabelled outside nested loops and labelled blocks, or naming `label`. Closures are other
/// loops' handlers: their jumps are their own.
fn jumps_to_loop(body: &[V2Stmt], label: Option<&str>, nested: bool, breaks: bool) -> bool {
    body.iter().any(|s| {
        let own =
            |l: &Option<String>| (l.is_none() && !nested) || (l.is_some() && l.as_deref() == label);
        match s {
            V2Stmt::Continue { label: l, .. } => own(l),
            V2Stmt::Break { label: l, .. } => breaks && own(l),
            V2Stmt::While { body, .. } => jumps_to_loop(body, label, true, breaks),
            V2Stmt::ForEach {
                body, else_body, ..
            } => {
                jumps_to_loop(body, label, true, breaks)
                    || else_body
                        .as_deref()
                        .is_some_and(|e| jumps_to_loop(e, label, nested, breaks))
            }
            // A `let` chain's block is no source label: unlabelled jumps pass through it.
            V2Stmt::Block {
                label: block, body, ..
            } => jumps_to_loop(
                body,
                label,
                nested || !crate::v2::ast::is_let_chain_label(block),
                breaks,
            ),
            other => {
                crate::v2::specialize::stmt_bodies(other)
                    .into_iter()
                    .any(|b| jumps_to_loop(b, label, nested, breaks))
                    || value_blocks(other)
                        .iter()
                        .any(|b| jumps_to_loop(b, label, nested, breaks))
            }
        }
    })
}

/// The bodies of the value blocks `s`'s own expressions hold (closures left out).
fn value_blocks(s: &V2Stmt) -> Vec<Vec<V2Stmt>> {
    let mut out = Vec::new();
    for e in crate::v2::specialize::stmt_exprs(s) {
        let mut own = e.clone();
        let mut scopes = Vec::new();
        crate::v2::lower::ast_facts::strip_scopes(&mut own, &mut scopes);
        out.extend(scopes.into_iter().filter_map(|x| match x {
            V2Expr::Block { body, .. } => Some(body),
            _ => None,
        }));
    }
    out
}

/// `body` with each `continue` of the loop it is the body of (unlabelled outside nested
/// loops and labelled blocks, or naming `label`) as `break 'pass` (the pass block's end,
/// where the loop's own step runs), and each unlabelled `break` of it as `break 'lp` (an
/// unlabelled `break` cannot leave the pass block). A jump in a labelled block of the body
/// that has no label is left alone: it cannot leave that block. Value blocks are not
/// rewritten; a jump of the loop there is noted.
fn retarget_jumps(
    body: &mut [V2Stmt],
    (label, pass, lp): (Option<&str>, &str, &str),
    nested: bool,
    out: &mut Retargeted,
) {
    let names = (label, pass, lp);
    for s in body.iter_mut() {
        if out.value_jump.is_none() {
            let blocks = value_blocks(s);
            if blocks
                .iter()
                .any(|b| jumps_to_loop(b, label, nested, false))
            {
                out.value_jump = Some((crate::v2::specialize::stmt_span(s), false));
            } else if blocks.iter().any(|b| jumps_to_loop(b, label, nested, true)) {
                out.value_jump = Some((crate::v2::specialize::stmt_span(s), true));
            }
        }
        match s {
            V2Stmt::Continue { span, label: l }
                if (l.is_none() && !nested) || (l.is_some() && l.as_deref() == label) =>
            {
                *s = V2Stmt::Break {
                    span: *span,
                    label: Some(pass.to_owned()),
                };
                out.continued = true;
            }
            V2Stmt::Break { span, label: None } if !nested => {
                *s = V2Stmt::Break {
                    span: *span,
                    label: Some(lp.to_owned()),
                };
            }
            V2Stmt::While { body, .. } => {
                retarget_jumps(body, names, true, out);
            }
            // A `let` chain's block is no source label: unlabelled jumps pass through it.
            V2Stmt::Block {
                label: block, body, ..
            } => {
                let nested = nested || !crate::v2::ast::is_let_chain_label(block);
                retarget_jumps(body, names, nested, out);
            }
            V2Stmt::ForEach {
                body, else_body, ..
            } => {
                retarget_jumps(body, names, true, out);
                if let Some(e) = else_body {
                    // A `for ... else` body runs outside its loop.
                    retarget_jumps(e, names, nested, out);
                }
            }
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
                retarget_jumps(then_body, names, nested, out);
                retarget_jumps(else_body, names, nested, out);
            }
            V2Stmt::LetSome { else_body, .. } => retarget_jumps(else_body, names, nested, out),
            V2Stmt::Guard { init, body, .. } => {
                for b in init.bodies_mut() {
                    retarget_jumps(b, names, nested, out);
                }
                retarget_jumps(body, names, nested, out);
            }
            V2Stmt::Match { arms, .. } => {
                for a in arms.iter_mut() {
                    retarget_jumps(&mut a.body, names, nested, out);
                }
            }
            _ => {}
        }
    }
}

impl<'a> TreeLowerer<'a> {
    /// `for binding in inner.take(count) { body }`: `count` is read once, before the loop
    /// (as Rust's `take(n)` reads its argument), into a hidden limit; the loop runs only when
    /// it is positive, and counts each pass after its body (a `continue` of the loop ends the
    /// pass block, so it counts too), leaving at the limit before the iterator steps again:
    /// `{ let k = 0; let n = count; if n > 0 { for b in inner { body k += 1;
    /// if k >= n { break; } } } }`, with the body in a `'pass: { .. }` block when a `continue`
    /// of the loop ends it. A literal count is its own limit, and `take(0)` (or less)
    /// is an error: the loop would never run.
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
        let counter = hidden("take", span);
        // A `continue` of the loop ends a pass block, so the pass still counts; the loop then
        // needs a label for the `break`s the block holds.
        let pass = hidden("pass", span);
        let lp = label.cloned().unwrap_or_else(|| hidden("loop", span));
        let mut pass_body = body.to_vec();
        let mut done = Retargeted::default();
        retarget_jumps(
            &mut pass_body,
            (label.map(String::as_str), &pass, &lp),
            false,
            &mut done,
        );
        // A raw block may jump to the loop's step, past the count.
        if crate::v2::specialize::stmts_any(body, &|x| matches!(x, V2Stmt::RawAir { .. })) {
            return Err(Error::at(
                span,
                "a '.take(n)' loop holds no 'raw { }' block: a raw jump could skip its count",
            ));
        }
        match done.value_jump {
            Some((at, false)) => {
                return Err(Error::at(
                    at,
                    "a '.take(n)' loop's 'continue' must be a statement, not inside a value block: the pass must count first",
                ));
            }
            Some((at, true)) if done.continued => {
                return Err(Error::at(
                    at,
                    "a '.take(n)' loop with a 'continue' takes its 'break' as a statement, not inside a value block",
                ));
            }
            _ => {}
        }
        let (pass_body, loop_label) = if done.continued {
            (
                vec![V2Stmt::Block {
                    span,
                    label: pass,
                    body: pass_body,
                    is_unsafe: false,
                }],
                Some(lp),
            )
        } else {
            (body.to_vec(), label.cloned())
        };
        let mut block = vec![V2Stmt::Let {
            tuple: None,
            span,
            name: counter.clone(),
            ty: Some(V2Type::I16),
            init: V2Expr::Int(span, 0),
            slot: None,
            temp: None,
            is_mut: false,
        }];
        let (limit, guarded) = match count {
            V2Expr::Int(_, n) if *n <= 0 => {
                return Err(Error::at(
                    count.span(),
                    "'.take(n)' with a count of 0 or less never runs the loop",
                ));
            }
            V2Expr::Unary {
                op: V2UnaryOp::Neg,
                inner,
                ..
            } if matches!(inner.as_ref(), V2Expr::Int(..)) => {
                return Err(Error::at(
                    count.span(),
                    "'.take(n)' with a count of 0 or less never runs the loop",
                ));
            }
            V2Expr::Int(..) => (count.clone(), false),
            _ => {
                let n = hidden("limit", span);
                block.push(V2Stmt::Let {
                    tuple: None,
                    span,
                    name: n.clone(),
                    ty: Some(V2Type::I16),
                    init: count.clone(),
                    slot: None,
                    temp: None,
                    is_mut: false,
                });
                (V2Expr::Ident(span, n), true)
            }
        };
        let k = || V2Expr::Ident(span, counter.clone());
        let mut looped = pass_body;
        looped.extend([
            V2Stmt::Assign {
                span,
                target: k(),
                op: V2AssignOp::Add,
                value: V2Expr::Int(span, 1),
                pad4: None,
            },
            V2Stmt::If {
                span,
                cond: V2Expr::Binary {
                    span,
                    lhs: Box::new(k()),
                    op: V2BinOp::Ge,
                    rhs: Box::new(limit.clone()),
                },
                then_body: vec![V2Stmt::Break { span, label: None }],
                else_body: Vec::new(),
            },
        ]);
        let lp = V2Stmt::ForEach {
            span,
            binding: binding.to_owned(),
            iter: inner.clone(),
            cancel_on_abort: false,
            body: looped,
            else_body: None,
            label: loop_label,
        };
        block.push(if guarded {
            V2Stmt::If {
                span,
                cond: V2Expr::Binary {
                    span,
                    lhs: Box::new(limit),
                    op: V2BinOp::Gt,
                    rhs: Box::new(V2Expr::Int(span, 0)),
                },
                then_body: vec![lp],
                else_body: Vec::new(),
            }
        } else {
            lp
        });
        self.lower_block(&block)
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
            tuple: None,
            span,
            name: hit.clone(),
            ty: Some(V2Type::Bool),
            init: V2Expr::Bool(span, false),
            slot: None,
            temp: None,
            is_mut: false,
        })?;
        let mut then_body = Vec::with_capacity(3);
        if let Some(found) = found {
            let ty = self.object_iter_value_type(iter)?;
            let air_name = self.local_air_name(found, None, span)?;
            self.emit_decl(&air_name);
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
                        tuple: None,
                        span,
                        name: name.to_owned(),
                        ty: None,
                        init: V2Expr::Ident(span, found.clone()),
                        slot: None,
                        temp: None,
                        is_mut: false,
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
