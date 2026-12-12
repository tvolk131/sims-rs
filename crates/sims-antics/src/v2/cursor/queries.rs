//! Statement queries: spills, nested blocks, mentions, cursor moves, writes and handle forms.

use super::*;

impl Spills {
    pub(super) fn fresh(&mut self, handle: &str) -> String {
        loop {
            let name = format!("__cursor_{handle}_{}", self.next);
            self.next += 1;
            if self.taken.insert(name.clone()) {
                return name;
            }
        }
    }
}

/// Every name `body` binds or reads (closures and raw code included).
pub(super) fn body_names(body: &[V2Stmt]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    walk_stmts(body, &mut |s| {
        out.extend(s.binding_names().cloned());
        if let V2Stmt::RawAir { code, .. } = s {
            out.extend(
                code.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                    .filter(|w| !w.is_empty())
                    .map(str::to_owned),
            );
        }
        for e in stmt_exprs(s) {
            walk_expr(e, &mut |x| match x {
                V2Expr::Ident(_, n) => {
                    out.insert(n.clone());
                }
                V2Expr::Closure { param, .. } => {
                    out.insert(param.clone());
                }
                _ => {}
            });
        }
    });
    out
}

/// The statement lists nested in `s` that a handle may be bound in, mutably: [`blocks_mut`]
/// and the diverging branches of a `let` initializer (`let x = if .. { ..; return ..; } else
/// { .. };`).
pub(super) fn handle_blocks_mut(s: &mut V2Stmt) -> Vec<&mut Vec<V2Stmt>> {
    fn init_blocks<'e>(e: &'e mut V2Expr, out: &mut Vec<&'e mut Vec<V2Stmt>>) {
        match e {
            V2Expr::Unsafe { inner, .. } => init_blocks(inner, out),
            V2Expr::Block { body, .. } => out.push(body),
            V2Expr::If {
                then_value,
                else_value,
                ..
            } => {
                init_blocks(then_value, out);
                init_blocks(else_value, out);
            }
            V2Expr::Match { arms, .. } => {
                for a in arms {
                    init_blocks(&mut a.value, out);
                }
            }
            _ => {}
        }
    }
    if let V2Stmt::Let { init, .. } = s {
        let mut out = Vec::new();
        init_blocks(init, &mut out);
        return out;
    }
    blocks_mut(s)
}

/// The statement lists nested in `s`, mutably (closure bodies left out: a handle is bound in
/// a statement list).
pub(super) fn blocks_mut(s: &mut V2Stmt) -> Vec<&mut Vec<V2Stmt>> {
    match s {
        V2Stmt::If {
            then_body,
            else_body,
            ..
        }
        | V2Stmt::IfLetSome {
            then_body,
            else_body,
            ..
        } => vec![then_body, else_body],
        V2Stmt::While { body, .. } | V2Stmt::Block { body, .. } => vec![body],
        V2Stmt::ForEach {
            body, else_body, ..
        } => {
            let mut out = vec![body];
            if let Some(e) = else_body {
                out.push(e);
            }
            out
        }
        V2Stmt::Match { arms, .. } => arms.iter_mut().map(|a| &mut a.body).collect(),
        V2Stmt::LetSome { else_body, .. } => vec![else_body],
        V2Stmt::Guard { init, body, .. } => {
            let mut out = init.bodies_mut();
            out.push(body);
            out
        }
        _ => Vec::new(),
    }
}

/// The statement lists nested in `s` that a handle may be bound in (closure bodies left out).
pub fn stmt_lists(s: &V2Stmt) -> Vec<&[V2Stmt]> {
    match s {
        V2Stmt::If {
            then_body,
            else_body,
            ..
        }
        | V2Stmt::IfLetSome {
            then_body,
            else_body,
            ..
        } => vec![then_body, else_body],
        V2Stmt::While { body, .. } | V2Stmt::Block { body, .. } => vec![body],
        V2Stmt::ForEach {
            body, else_body, ..
        } => std::iter::once(body.as_slice())
            .chain(else_body.as_deref())
            .collect(),
        V2Stmt::Match { arms, .. } => arms.iter().map(|a| a.body.as_slice()).collect(),
        V2Stmt::LetSome { else_body, .. } => vec![else_body],
        V2Stmt::Guard { init, body, .. } => {
            let mut out = init.bodies();
            out.push(body);
            out
        }
        _ => Vec::new(),
    }
}

pub(super) fn is_cursor(e: &V2Expr) -> bool {
    matches!(e, V2Expr::Ident(_, n) if n == CURSOR)
}

/// Whether `s` (nested statements included) names `name` as an identifier.
pub(crate) fn mentions(s: &V2Stmt, name: &str) -> bool {
    let list = std::slice::from_ref(s);
    let mut found = false;
    walk_stmts(list, &mut |st| {
        for e in stmt_exprs(st) {
            found |= names_in_expr(e, name, mentions);
        }
    });
    found
}

/// Whether `e` names `name`, in the bodies of its closures (`|p| p.id == o.id`, which read the
/// cursor where the expression runs; unless `p` is `name`) and diverging blocks too: `in_body`
/// says whether one of their statements does.
pub(super) fn names_in_expr(e: &V2Expr, name: &str, in_body: fn(&V2Stmt, &str) -> bool) -> bool {
    let mut found = false;
    walk_expr(e, &mut |x| match x {
        V2Expr::Ident(_, n) => found |= n == name,
        V2Expr::Closure { param, body, .. } if param != name => {
            found |= body.iter().any(|b| in_body(b, name));
        }
        V2Expr::Block { body, .. } => found |= body.iter().any(|b| in_body(b, name)),
        _ => {}
    });
    found
}

pub(super) fn raw_word(code: &str, name: &str) -> bool {
    code.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .any(|w| w == name)
}

/// Whether `s` may move the cursor: an assignment to it, a `&mut stack_obj` destination (or
/// either of a mutable handle of `moving_fns`, [`MovingFns::writes_handle`]), an object loop
/// (which leaves the cursor where its exits put it), a builtin that moves it without naming it (`find_best_object(..)`, `CreateObject..spawn_into_stack()`, a
/// `SetToNext` step: `crate::v2::lower::node_moves_cursor_implicitly`), a call of one of
/// `moving_fns` (inline helpers that do), a raw block that may write it, or a handle not yet
/// rewritten (`let o: Object = E;`). A call of a tree
/// never does: the callee's frame has a stack object of its own.
pub fn moves_cursor(s: &V2Stmt, moving_fns: &MovingFns) -> bool {
    let list = std::slice::from_ref(s);
    let mut found = false;
    walk_stmts(list, &mut |st| match st {
        V2Stmt::RawAir { code, .. } => found |= crate::v2::lower::raw_moves_cursor(code),
        // `stack_obj = E;`, or `o = E;` of a mutable handle (which is the cursor).
        V2Stmt::Assign { target, .. } if moving_fns.writes_handle(target) => found = true,
        // `Some(o: Object)` leaves the object its value finds or makes in the cursor.
        V2Stmt::LetSome { .. } | V2Stmt::IfLetSome { .. } if option_handle(st).is_some() => {
            found = true;
        }
        // A handle not yet rewritten: `let o: Object = E;` is `stack_obj = E;`.
        V2Stmt::Let { .. } if handle_let(st).is_some_and(|(_, _, init)| !is_cursor(init)) => {
            found = true;
        }
        V2Stmt::ForEach { iter, .. }
            if !matches!(
                iter,
                crate::v2::ast::ForEachIter::Range { .. } | crate::v2::ast::ForEachIter::Anim(_)
            ) =>
        {
            found = true;
        }
        // A value binding of a spawn (`Some(k: ObjectId) = CreateObject::new(..)..spawn()`)
        // puts the cursor back after it saves the new object: only its operands may move it.
        V2Stmt::LetSome { init, .. } | V2Stmt::IfLetSome { init, .. } if spawn_find(init) => {
            if let V2Expr::MethodCall { receiver, args, .. } = init {
                for e in std::iter::once(receiver.as_ref()).chain(args.iter().map(|a| &a.value)) {
                    found |= moves_cursor_expr(e, moving_fns);
                }
            }
        }
        _ => {
            for e in stmt_exprs(st) {
                found |= moves_cursor_expr(e, moving_fns);
            }
        }
    });
    found
}

/// Whether `e` calls one of `fns` (`f(..)` or `self.f(..)`) in a way that may move the cursor.
pub(super) fn calls_one_of(e: &V2Expr, fns: &MovingFns) -> bool {
    match e {
        V2Expr::Call { callee, args, .. } => {
            matches!(callee.as_ref(), V2Expr::Ident(_, n) if fns.moves(n, args.len()))
        }
        V2Expr::MethodCall {
            receiver,
            method,
            args,
            ..
        } => {
            matches!(receiver.as_ref(), V2Expr::Ident(_, r) if r == "self")
                && fns.moves(method, args.len())
        }
        _ => false,
    }
}

/// Whether `list` (nested statements and closures included) binds `name` again.
pub(super) fn rebinds(list: &[V2Stmt], name: &str) -> Option<Span> {
    let mut at = None;
    walk_stmts(list, &mut |s| {
        let bound = s.binds(name).then(|| stmt_span(s));
        at = at.or(bound);
        for e in stmt_exprs(s) {
            walk_expr(e, &mut |x| {
                if let V2Expr::Closure { span, param, .. } = x
                    && param == name
                {
                    at = at.or(Some(*span));
                }
            });
        }
    });
    at
}

/// Whether `list` assigns `name` or borrows it mutably.
pub(super) fn writes(list: &[V2Stmt], name: &str) -> Option<Span> {
    let mut at = None;
    walk_stmts(list, &mut |s| {
        if let V2Stmt::Assign { target, span, .. } = s
            && matches!(target, V2Expr::Ident(_, n) if n == name)
        {
            at = at.or(Some(*span));
        }
        for e in stmt_exprs(s) {
            walk_expr(e, &mut |x| {
                if let V2Expr::MutRef { inner, span } = x
                    && matches!(inner.as_ref(), V2Expr::Ident(_, n) if n == name)
                {
                    at = at.or(Some(*span));
                }
            });
        }
    });
    at
}

/// Whether `s` (nested statements included) reads `name`: names it anywhere but as the target
/// of an assignment `name = E;`.
pub(super) fn reads_handle(s: &V2Stmt, name: &str) -> bool {
    let mut found = false;
    walk_stmts(std::slice::from_ref(s), &mut |st| {
        let exprs = match st {
            V2Stmt::Assign {
                target: V2Expr::Ident(_, n),
                op: V2AssignOp::Set,
                value,
                ..
            } if n == name => vec![value],
            _ => stmt_exprs(st),
        };
        for e in exprs {
            found |= names_in_expr(e, name, reads_handle);
        }
    });
    found
}

/// The first write of mutable handle `name` in `list` that is neither `name = E;` nor a
/// `SetToNext` step's destination (`SetToNext::..step(&mut name)`), and why.
pub(super) fn bad_handle_write(list: &[V2Stmt], name: &str) -> Option<(Span, String)> {
    let mut bad = None;
    walk_stmts(list, &mut |s| {
        if let V2Stmt::Assign {
            span, target, op, ..
        } = s
            && is_ident(target, name)
            && *op != V2AssignOp::Set
        {
            bad = Some(bad.take().unwrap_or((
                *span,
                format!(
                    "cursor handle '{name}' names an object: assign it whole ('{name} = E;'), with no compound assignment"
                ),
            )));
        }
        for e in stmt_exprs(s) {
            // The `&mut name` a `SetToNext` step writes its next object to.
            let mut steps = Vec::new();
            walk_expr(e, &mut |x| {
                if let Some(chain) = crate::v2::lower::extract_builder_chain(x)
                    && chain.noun == "SetToNext"
                    && chain.terminal == "step"
                    && let [a] = chain.terminal_args
                    && let V2Expr::MutRef { span, inner } = &a.value
                    && is_ident(inner, name)
                {
                    steps.push(*span);
                }
            });
            walk_expr(e, &mut |x| match x {
                V2Expr::MutRef { span, inner }
                    if is_ident(inner, name) && !steps.contains(span) =>
                {
                    bad = Some(bad.take().unwrap_or((
                        *span,
                        format!(
                            "'&mut {name}' only steps cursor handle '{name}' ('SetToNext::..step(&mut {name})'): assign it ('{name} = E;') to move it elsewhere"
                        ),
                    )));
                }
                V2Expr::Closure { span, body, .. }
                    if writes(body, name).is_some() || bad_handle_write(body, name).is_some() =>
                {
                    bad = Some(bad.take().unwrap_or((
                        *span,
                        format!("a closure cannot assign or step cursor handle '{name}'"),
                    )));
                }
                _ => {}
            });
        }
    });
    bad
}

/// `let [mut] name: Object = init;` (no `#[slot]`): a handle.
pub(super) fn handle_let(s: &V2Stmt) -> Option<(Span, &str, &V2Expr)> {
    match s {
        V2Stmt::Let {
            span,
            name,
            tuple: None,
            ty: Some(V2Type::Object),
            init,
            slot: None,
            temp: None,
            is_mut: _,
        } => Some((*span, name.as_str(), init)),
        _ => None,
    }
}

/// Whether `s` binds a mutable handle (`let mut o: Object = E;`).
pub(super) fn mut_handle(s: &V2Stmt) -> bool {
    handle_let(s).is_some() && matches!(s, V2Stmt::Let { is_mut: true, .. })
}

/// `Some(o: Object)`, a pattern binding a cursor handle: `let Some(o: Object) = P else { .. };`
/// or `if let Some(o: Object) = P { .. }` (and `while let Some(o: Object) = P { .. }`, which the
/// parser reads as `loop { let Some(o: Object) = P else { break; }; .. }`);
/// `Some(mut o: Object)` (whose type the parser
/// records as `&mut Object`, which no pattern spells); and `Some(o)` / `Some(mut o)` of a
/// [`first_find`] or a [`spawn_find`], whose `Some` is an `Object` ([`object_option`]).
pub(super) fn option_handle(s: &V2Stmt) -> Option<(Span, &str, &V2Expr)> {
    match s {
        V2Stmt::LetSome {
            span,
            name,
            tuple: None,
            ty,
            init,
            ..
        }
        | V2Stmt::IfLetSome {
            span,
            name,
            tuple: None,
            ty,
            init,
            ..
        } if handle_pattern_type(ty.as_ref(), init).is_some() => Some((*span, name.as_str(), init)),
        _ => None,
    }
}

/// Whether a `Some(..)` pattern of type `ty` (as the parser records it) binding `init`'s value
/// binds a cursor handle, and if so whether it is mutable ([`option_handle`]).
fn handle_pattern_type(ty: Option<&V2Type>, init: &V2Expr) -> Option<bool> {
    match ty {
        Some(V2Type::Object) => Some(false),
        Some(V2Type::MutRef(inner)) if **inner == V2Type::Object => Some(true),
        None if object_option(init) => Some(false),
        _ => None,
    }
}

/// Whether `s` binds a mutable handle with a `Some(mut o)` pattern ([`option_handle`]).
pub(super) fn mut_option_handle(s: &V2Stmt) -> bool {
    matches!(
        s,
        V2Stmt::LetSome { ty, init, .. } | V2Stmt::IfLetSome { ty, init, .. }
            if option_handle(s).is_some() && handle_pattern_type(ty.as_ref(), init) == Some(true)
    )
}

/// The condition that runs `init`, a builtin that leaves the object it finds or makes in the
/// cursor and returns whether it did: `find_best_object(..)` as written, a
/// `CreateObject::..spawn()` chain as `..spawn_into_stack()`, a `SetToNext::..first()` as its
/// step after the statement that starts it ([`first_step`]).
pub(super) fn cursor_producer(
    span: Span,
    name: &str,
    init: &V2Expr,
    moving_fns: &MovingFns,
) -> Result<(Option<V2Stmt>, V2Expr)> {
    if object_option(init) {
        return object_step(init);
    }
    cursor_builtin(span, name, init, moving_fns).map(|cond| (None, cond))
}
