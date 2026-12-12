//! Cursor builtins, `CreateObject::new(..)..spawn()` and `SetToNext::X(..).first()`.

use super::*;

/// [`cursor_producer`] of a builtin that finds or makes the object.
pub(super) fn cursor_builtin(
    span: Span,
    name: &str,
    init: &V2Expr,
    moving_fns: &MovingFns,
) -> Result<V2Expr> {
    match init {
        V2Expr::Call {
            callee, type_args, ..
        } if matches!(callee.as_ref(), V2Expr::Ident(_, n) if n == FIND_BEST_OBJECT) => {
            if moving_fns.may_move(FIND_BEST_OBJECT) {
                return Err(Error::at(
                    span,
                    format!(
                        "'find_best_object' here calls the tree or function of that name, not the builtin, so 'Some({name}: Object)' cannot bind it"
                    ),
                ));
            }
            if !type_args.is_empty() {
                return Err(Error::at(
                    span,
                    format!(
                        "'find_best_object::<T>' checks its pick against T and binds it as a value: write 'Some({name})', not the cursor handle 'Some({name}: Object)'"
                    ),
                ));
            }
            Ok(init.clone())
        }
        V2Expr::MethodCall {
            span: mspan,
            receiver,
            method,
            type_args,
            args,
        } if method == "spawn"
            && crate::v2::lower::extract_builder_chain(init)
                .is_some_and(|c| c.noun == "CreateObject") =>
        {
            Ok(V2Expr::MethodCall {
                span: *mspan,
                receiver: receiver.clone(),
                method: "spawn_into_stack".to_owned(),
                type_args: type_args.clone(),
                args: args.clone(),
            })
        }
        _ => Err(Error::at(
            span,
            format!(
                "'Some({name}: Object)' names the object the cursor holds, so it binds 'find_best_object(..)', 'CreateObject::..spawn()' or 'SetToNext::..first()', which leave the object they find or make in the cursor"
            ),
        )),
    }
}

/// Whether `e` is `CreateObject::new(..)...spawn()` ([`SPAWN`]).
pub(crate) fn spawn_find(e: &V2Expr) -> bool {
    matches!(e, V2Expr::MethodCall { method, .. } if method == SPAWN)
        && crate::v2::lower::extract_builder_chain(e)
            .is_some_and(|c| c.noun == "CreateObject" && c.ctor == "new")
}

/// Whether `e` is an `Option<Object>` whose `Some` is the object it leaves in the cursor: a
/// [`first_find`] or a [`spawn_find`].
pub(crate) fn object_option(e: &V2Expr) -> bool {
    first_find(e).is_some() || spawn_find(e)
}

/// `CreateObject::new(..)...spawn()` ([`spawn_find`]) as the condition that makes the object
/// and leaves it in the cursor: `..spawn_into_stack()`.
fn spawn_step(e: &V2Expr) -> Result<V2Expr> {
    let V2Expr::MethodCall {
        span,
        receiver,
        type_args,
        args,
        ..
    } = e
    else {
        unreachable!("spawn_find matches a method call");
    };
    if !type_args.is_empty() || !args.is_empty() {
        return Err(Error::at(
            *span,
            "'CreateObject::..spawn()' takes no argument (make a typed object with 'CreateObject::typed::<T>()')",
        ));
    }
    Ok(V2Expr::MethodCall {
        span: *span,
        receiver: receiver.clone(),
        method: "spawn_into_stack".to_owned(),
        type_args: Vec::new(),
        args: Vec::new(),
    })
}

/// What `CreateObject::new(..)..spawn()` takes, for the message refusing another use of it.
pub(crate) const SPAWN_USES: &str = "'CreateObject::new(..)..spawn()' is an 'Option<Object>': bind it ('if let Some(o) = ..spawn() { .. }', 'let Some(o) = ..spawn() else { .. };', 'let o = ..spawn()?;'), test it with '.is_some()' / '.is_none()' in a condition, or drop it with 'let _ = ..spawn();'";

/// `e`, an [`object_option`], as the statement that starts it (none for a spawn) and the
/// condition that is `true` when it leaves the object in the cursor.
pub(super) fn object_step(e: &V2Expr) -> Result<(Option<V2Stmt>, V2Expr)> {
    if first_find(e).is_some() {
        let (start, step) = first_step(e)?;
        return Ok((Some(start), step));
    }
    spawn_step(e).map(|step| (None, step))
}

/// Rewrites each `X.spawn().is_some()` (`.is_none()`) of `e` outside a nested block to
/// `X.spawn_into_stack()` (`!X.spawn_into_stack()`) ([`spawn_step`]), as `X.spawn_into_stack()`
/// may stand anywhere a `bool` may: a call's argument or a parameter default too. A spawn starts
/// no search, so unlike a [`first_find`] it may be any operand.
pub(super) fn expand_spawn_tests(e: &mut V2Expr) -> Result<()> {
    if let V2Expr::MethodCall {
        span,
        receiver,
        method,
        type_args,
        args,
    } = e
        && matches!(method.as_str(), "is_some" | "is_none")
        && spawn_find(receiver)
    {
        let span = *span;
        if !type_args.is_empty() || !args.is_empty() {
            return Err(Error::at(span, format!("'.{method}()' takes no argument")));
        }
        let step = spawn_step(receiver)?;
        *e = if method == "is_some" {
            step
        } else {
            V2Expr::Unary {
                span,
                op: crate::v2::ast::V2UnaryOp::Not,
                inner: Box::new(step),
            }
        };
        return Ok(());
    }
    if let V2Expr::Call { callee, args, .. } = e {
        expand_spawn_tests(callee)?;
        for a in args {
            expand_spawn_tests(&mut a.value)?;
        }
        return Ok(());
    }
    if let V2Expr::MethodCall { receiver, args, .. } = e {
        expand_spawn_tests(receiver)?;
        for a in args {
            expand_spawn_tests(&mut a.value)?;
        }
        return Ok(());
    }
    for c in children_mut(e) {
        expand_spawn_tests(c)?;
    }
    Ok(())
}

/// `SetToNext::X(..).first()`: the first object the `SetToNext` step finds from the start of
/// the lot, as an `Option<Object>`. It is `stack_obj = 0;` and then the step, whose `true` leaves
/// the object in the cursor: `.step()`, or `.step(&mut stack_obj)` under `#[stack_obj]`
/// ([`FIRST_STACK_OBJ`]).
pub(crate) const FIRST: &str = "first";

/// `.first()` in a statement under `#[stack_obj]`: its step names its destination
/// (`.step(&mut stack_obj)`, flag 0x80, as `#[stack_obj] for` steps). The parser spells it so;
/// no source can, as it starts with a digit.
pub(crate) const FIRST_STACK_OBJ: &str = "0first_stack_obj";

/// The `SetToNext::X(..)` chain of `e` (without its `.first()`) and whether its step names its
/// destination, when `e` is `SetToNext::X(..).first()` ([`FIRST`]).
pub(crate) fn first_find(e: &V2Expr) -> Option<(&V2Expr, bool)> {
    let V2Expr::MethodCall {
        receiver, method, ..
    } = e
    else {
        return None;
    };
    let dest = match method.as_str() {
        FIRST => false,
        FIRST_STACK_OBJ => true,
        _ => return None,
    };
    let chain = crate::v2::lower::extract_builder_chain(e)?;
    (chain.noun == "SetToNext").then_some((receiver.as_ref(), dest))
}

/// `SetToNext::X(..).first()` ([`first_find`]) as the statement that starts it
/// (`stack_obj = 0;`) and the step that then finds the object (`SetToNext::X(..).step()`, or
/// `.step(&mut stack_obj)`), which is `true` when it leaves one in the cursor.
pub(super) fn first_step(e: &V2Expr) -> Result<(V2Stmt, V2Expr)> {
    let Some((chain, dest)) = first_find(e) else {
        unreachable!("first_step of a SetToNext::..first()");
    };
    let V2Expr::MethodCall {
        span,
        type_args,
        args,
        ..
    } = e
    else {
        unreachable!("first_find matches a method call");
    };
    let span = *span;
    if !type_args.is_empty() || !args.is_empty() {
        return Err(Error::at(
            span,
            "'SetToNext::..first()' takes no argument: it finds from the start of the lot (step a cursor with '.step(&mut o)' to go on from one)",
        ));
    }
    let cursor = || V2Expr::Ident(span, CURSOR.to_owned());
    let args = if dest {
        vec![CallArg {
            span,
            value: V2Expr::MutRef {
                span,
                inner: Box::new(cursor()),
            },
        }]
    } else {
        Vec::new()
    };
    let start = V2Stmt::Assign {
        span,
        target: cursor(),
        op: V2AssignOp::Set,
        value: V2Expr::Int(span, 0),
        pad4: None,
    };
    let step = V2Expr::MethodCall {
        span,
        receiver: Box::new(chain.clone()),
        method: "step".to_owned(),
        type_args: Vec::new(),
        args,
    };
    Ok((start, step))
}

/// The statement `F.first()?` stands for once its search has started ([`first_step`]),
/// `step` its step, or `F.spawn()?` with `step` its `..spawn_into_stack()` ([`spawn_step`]):
/// what `?` does on an `Option` in the body ([`TryExit`]). `producer` names the method in a
/// message.
fn first_try(
    span: Span,
    try_span: Span,
    step: V2Expr,
    try_exit: TryExit<'_>,
    producer: &str,
) -> Result<V2Stmt> {
    match try_exit {
        TryExit::Tree => Ok(V2Stmt::Expr {
            span,
            expr: V2Expr::Try {
                span: try_span,
                inner: Box::new(step),
                assert: false,
            },
        }),
        TryExit::Helper(Some(V2Type::Option(_))) => Ok(V2Stmt::If {
            span,
            cond: V2Expr::Unary {
                span,
                op: crate::v2::ast::V2UnaryOp::Not,
                inner: Box::new(step),
            },
            then_body: vec![V2Stmt::Return {
                span,
                value: Some(V2Expr::Ident(span, "None".to_owned())),
                bare_error: false,
            }],
            else_body: Vec::new(),
        }),
        TryExit::Helper(ret) => Err(Error::at(
            try_span,
            format!(
                "cannot use '?' on 'Option<Object>' in a function that returns '{}': declare the function '-> Option<..>', or bind the object with 'let Some(o) = ..{producer}() else {{ .. }};'",
                ret.map_or_else(|| "()".to_owned(), V2Type::display_name)
            ),
        )),
    }
}

/// Whether `e` holds a `SetToNext::..first()`: a guard whose body is one such value keeps its
/// block, which [`expand_first_finds`] rewrites.
pub(crate) fn mentions_first(e: &V2Expr) -> bool {
    let mut found = false;
    walk_expr(e, &mut |x| found |= first_find(x).is_some());
    found
}

/// What `SetToNext::..first()` takes, for the message refusing another use of it.
pub(crate) const FIRST_USES: &str = "'SetToNext::..first()' is an 'Option<Object>': bind it ('if let Some(o) = ..first() { .. }', 'let Some(o) = ..first() else { .. };', 'let o = ..first()?;'), or test it with '.is_some()' / '.is_none()' as the first operand of an 'if' or 'while' condition, a 'return' value, a 'let' initializer or an expression statement (a later operand would start the search after the ones before it: write a 'let' chain, 'if a && let Some(o) = ..first() { .. }')";

/// `let [mut] o[: Object] = P?;`, `P` an [`object_option`] (`SetToNext::X(..).first()` or
/// `CreateObject::new(..)..spawn()`): the handle's name and whether it is mutable
/// ([`expand_first_finds`]).
pub(super) fn first_let(s: &V2Stmt) -> Option<(Span, &str, bool)> {
    match s {
        V2Stmt::Let {
            span,
            name,
            tuple: None,
            ty: None | Some(V2Type::Object),
            init:
                V2Expr::Try {
                    inner,
                    assert: false,
                    ..
                },
            slot: None,
            temp: None,
            is_mut,
        } if object_option(inner) => Some((*span, name.as_str(), *is_mut)),
        _ => None,
    }
}

/// The expression of `s` whose first operand (under `!`, `&&`, `||`, `?` and `unsafe`) is
/// evaluated before anything else `s` does: an `if`'s condition, a `return`'s value, an
/// expression statement's, a `let` initializer's or an assignment's value.
fn first_operand_site(s: &mut V2Stmt) -> Option<&mut V2Expr> {
    fn first_operand(e: &mut V2Expr) -> &mut V2Expr {
        match e {
            V2Expr::Unary {
                op: crate::v2::ast::V2UnaryOp::Not,
                inner,
                ..
            }
            | V2Expr::Try { inner, .. }
            | V2Expr::Unsafe { inner, .. } => first_operand(inner),
            V2Expr::Binary {
                op: V2BinOp::And | V2BinOp::Or,
                lhs,
                ..
            } => first_operand(lhs),
            other => other,
        }
    }
    match s {
        V2Stmt::If { cond: e, .. }
        | V2Stmt::Return { value: Some(e), .. }
        | V2Stmt::Expr { expr: e, .. }
        | V2Stmt::Assign { value: e, .. }
        | V2Stmt::Let {
            init: e,
            slot: None,
            temp: None,
            ..
        } => Some(first_operand(e)),
        _ => None,
    }
}

/// Rewrites the `SetToNext::X(..).first()` of each statement of `list` (not of the lists
/// nested in it) that takes one outside a `Some(..)` pattern ([`expand_option_handles`]) to the
/// statement that starts the search (`stack_obj = 0;`, [`first_step`]) and the statement with
/// the step:
/// - `let [mut] o[: Object] = F.first()?;` is `stack_obj = 0; F.step()?;` and the handle
///   `let [mut] o: Object = stack_obj;` (none for `let _`);
/// - `F.first()?;` is `stack_obj = 0; F.step()?;`;
/// - `F.first().is_some()` (`.is_none()`) as the first operand of a statement
///   ([`first_operand_site`]) is the step (`!` the step) after `stack_obj = 0;`.
///
/// Any other use is refused when lowered ([`FIRST_USES`]). Each `CreateObject::new(..)..spawn()`
/// ([`spawn_find`]) is rewritten the same way, with no statement before it:
/// - `let [mut] o[: Object] = S.spawn()?;` is `S.spawn_into_stack()?;` and the handle;
/// - `S.spawn()?;` is `S.spawn_into_stack()?;`;
/// - `let _ = S.spawn();` is `S.spawn_into_stack();`;
/// - `S.spawn().is_some()` (`.is_none()`) is `S.spawn_into_stack()` (`!` it) wherever a
///   statement's condition or value spells it ([`expand_spawn_tests`]), as a spawn starts no
///   search the operands before it could move.
///
/// Any other use is refused when lowered ([`SPAWN_USES`]).
pub(super) fn expand_first_finds(list: &mut Vec<V2Stmt>, try_exit: TryExit<'_>) -> Result<()> {
    let mut found = false;
    for s in list.iter() {
        for e in stmt_exprs(s) {
            walk_expr(e, &mut |x| found |= object_option(x));
        }
    }
    if !found {
        return Ok(());
    }
    let mut out = Vec::with_capacity(list.len() + 1);
    for mut s in std::mem::take(list) {
        if let V2Stmt::LetSome {
            span,
            init,
            name,
            tuple,
            ..
        }
        | V2Stmt::IfLetSome {
            span,
            init,
            name,
            tuple,
            ..
        } = &s
            && first_find(init).is_some()
            && option_handle(&s).is_none()
        {
            let name = if tuple.is_some() { "o" } else { name.as_str() };
            return Err(Error::at(
                *span,
                format!(
                    "'SetToNext::..first()' finds an 'Object', which names the object the cursor holds: bind it as 'Some({name})' or 'Some(mut {name})' (or 'Some({name}: Object)'), and read a value from it ('let id = {name}.id;')"
                ),
            ));
        }
        if let Some((span, name, is_mut)) = first_let(&s) {
            let V2Stmt::Let {
                init:
                    V2Expr::Try {
                        inner,
                        span: try_span,
                        ..
                    },
                ..
            } = &s
            else {
                unreachable!("first_let matches a 'let' of a '?'");
            };
            let (start, step) = object_step(inner)?;
            let producer = if start.is_some() { FIRST } else { SPAWN };
            out.extend(start);
            out.push(first_try(span, *try_span, step, try_exit, producer)?);
            if name != "_" {
                out.push(V2Stmt::Let {
                    span,
                    name: name.to_owned(),
                    tuple: None,
                    ty: Some(V2Type::Object),
                    init: V2Expr::Ident(span, CURSOR.to_owned()),
                    slot: None,
                    temp: None,
                    is_mut,
                });
            }
            continue;
        }
        if let V2Stmt::Expr {
            span,
            expr:
                V2Expr::Try {
                    inner,
                    assert,
                    span: try_span,
                },
        } = &s
            && object_option(inner)
        {
            let (what, producer) = if first_find(inner).is_some() {
                ("SetToNext::..first()", FIRST)
            } else {
                ("CreateObject::..spawn()", SPAWN)
            };
            if *assert {
                return Err(Error::at(
                    *try_span,
                    format!(
                        "'assert!' takes a 'bool', and '{what}' is an 'Option<Object>': write 'assert!(..{producer}().is_some())'"
                    ),
                ));
            }
            let (start, step) = object_step(inner)?;
            out.extend(start);
            out.push(first_try(*span, *try_span, step, try_exit, producer)?);
            continue;
        }
        // `let _ = S.spawn();` drops the object it makes, which stays in the cursor.
        if let V2Stmt::Let {
            span,
            name,
            tuple: None,
            ty: None,
            init,
            slot: None,
            temp: None,
            is_mut: false,
        } = &s
            && name == "_"
            && spawn_find(init)
        {
            out.push(V2Stmt::Expr {
                span: *span,
                expr: spawn_step(init)?,
            });
            continue;
        }
        // A whole statement `F.first().is_none();` runs the search and drops its result, as
        // `.is_some();` does: it is the step, whose negation would be a statement that does
        // nothing. So is a whole `S.spawn().is_none();`.
        let whole = matches!(
            &s,
            V2Stmt::Expr {
                expr: V2Expr::MethodCall { .. },
                ..
            }
        );
        if whole
            && let V2Stmt::Expr {
                expr:
                    V2Expr::MethodCall {
                        receiver,
                        method,
                        type_args,
                        args,
                        ..
                    },
                ..
            } = &mut s
            && method == "is_none"
            && type_args.is_empty()
            && args.is_empty()
            && spawn_find(receiver)
        {
            "is_some".clone_into(method);
        }
        for e in stmt_exprs_mut(&mut s) {
            expand_spawn_tests(e)?;
        }
        if let Some(e) = first_operand_site(&mut s)
            && let V2Expr::MethodCall {
                span,
                receiver,
                method,
                type_args,
                args,
            } = e
            && matches!(method.as_str(), "is_some" | "is_none")
            && first_find(receiver).is_some()
        {
            let span = *span;
            if !type_args.is_empty() || !args.is_empty() {
                return Err(Error::at(span, format!("'.{method}()' takes no argument")));
            }
            let (start, step) = first_step(receiver)?;
            *e = if method == "is_some" || whole {
                step
            } else {
                V2Expr::Unary {
                    span,
                    op: crate::v2::ast::V2UnaryOp::Not,
                    inner: Box::new(step),
                }
            };
            out.push(start);
        }
        out.push(s);
    }
    *list = out;
    Ok(())
}
