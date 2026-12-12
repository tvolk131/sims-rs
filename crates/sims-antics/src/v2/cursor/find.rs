//! `SetToNext::X(..).find(|o| test)` and `Option<Object>` handles.

use super::*;

/// `SetToNext::X(..).find(|o| test)`: the first object from the start of the lot that passes
/// `test`, as an `Option<Object>` (v3.4 Wave 10D-1). Only `let Some(x) = ..find(|o| ..) else {
/// .. };` binds it ([`expand_find_lets`]): the search is a loop, and `x` names the object the
/// cursor holds after it, for the rest of the block.
pub(crate) const FIND: &str = "find";

/// `.find(..)` in a statement under `#[stack_obj]`: its step names its destination
/// (`.step(&mut stack_obj)`), as [`FIRST_STACK_OBJ`]'s does. The parser spells it so; no source
/// can, as it starts with a digit.
pub(crate) const FIND_STACK_OBJ: &str = "0find_stack_obj";

/// The `SetToNext::X(..)` chain of `e` (without its `.find(..)`), whether its step names its
/// destination, and the method's arguments, when `e` is `SetToNext::X(..).find(..)` ([`FIND`]).
pub(crate) fn set_find(e: &V2Expr) -> Option<(&V2Expr, bool, &[CallArg])> {
    let V2Expr::MethodCall {
        receiver,
        method,
        args,
        ..
    } = e
    else {
        return None;
    };
    let dest = match method.as_str() {
        FIND => false,
        FIND_STACK_OBJ => true,
        _ => return None,
    };
    let chain = crate::v2::lower::extract_builder_chain(e)?;
    (chain.noun == "SetToNext").then_some((receiver.as_ref(), dest, args.as_slice()))
}

/// What `SetToNext::..find(..)` takes, for the message refusing another use of it.
pub(crate) const FIND_USES: &str = "'SetToNext::..find(|o| test)' is an 'Option<Object>' that only a 'let .. else' binds: 'let Some(o) = SetToNext::..find(|o| test) else { .. };' (its else-block diverges, and 'o' names the object found for the rest of the block)";

/// Rewrites each `let Some(x) = S.find(|o| T) else { E };` of `list` (not of the lists nested
/// in it), `S` a `SetToNext::X(..)` chain ([`set_find`]), to the search it stands for: the
/// statement that starts it (`stack_obj = 0;`, as [`first_step`]'s), then
///
/// ```text
/// loop {
///     if !S.step() { E }
///     let o: Object = stack_obj;
///     <T's statements>
///     if <T's value> { break; }
/// }
/// let x: Object = stack_obj;
/// ```
///
/// with `.step(&mut stack_obj)` under `#[stack_obj]` ([`FIND_STACK_OBJ`]) and `let mut x` for
/// `Some(mut x)`. `o` and `x` name the cursor, so the handles cost nothing: the nodes are the
/// step loop's. `E` must diverge, and it runs inside the search's loop, so a `break` or
/// `continue` of its own (one no loop inside `E` owns) is refused: it would leave the search,
/// where Rust's `let .. else` leaves the loop around it. `T` is the closure's one value, or a
/// block ending in one; it may not leave the search (`return`, `?`, `break`, `continue`).
pub(super) fn expand_find_lets(list: &mut Vec<V2Stmt>, moving_fns: &MovingFns) -> Result<()> {
    let finds = |s: &V2Stmt| matches!(s, V2Stmt::LetSome { init, .. } | V2Stmt::IfLetSome { init, .. } if set_find(init).is_some());
    if !list.iter().any(finds) {
        return Ok(());
    }
    let mut out = Vec::with_capacity(list.len() + 2);
    for s in std::mem::take(list) {
        if !finds(&s) {
            out.push(s);
            continue;
        }
        if let V2Stmt::IfLetSome { span, .. } = s {
            return Err(Error::at(span, FIND_USES));
        }
        let V2Stmt::LetSome {
            span,
            name,
            tuple,
            ty,
            init,
            else_body,
        } = s
        else {
            unreachable!("finds matched a 'let Some' or 'if let Some'");
        };
        let Some((chain, dest, args)) = set_find(&init) else {
            unreachable!("finds matched a SetToNext::..find(..)");
        };
        if let V2Expr::MethodCall { type_args, .. } = &init
            && !type_args.is_empty()
        {
            return Err(Error::at(
                init.span(),
                "'SetToNext::..find(..)' takes no type arguments: it finds an 'Object'",
            ));
        }
        let is_mut = match (&tuple, &ty) {
            (None, None | Some(V2Type::Object)) => false,
            (None, Some(V2Type::MutRef(inner))) if **inner == V2Type::Object => true,
            _ => {
                return Err(Error::at(
                    span,
                    "'SetToNext::..find(..)' finds an 'Object', which names the object the cursor holds: bind it as 'Some(o)' or 'Some(mut o)' (or 'Some(o: Object)'), and read a value from it ('let id = o.id;')",
                ));
            }
        };
        let (param, body) = match args {
            [
                CallArg {
                    value: V2Expr::Closure { param, body, .. },
                    ..
                },
            ] if !param.is_empty() => (param.clone(), body.clone()),
            _ => {
                return Err(Error::at(
                    init.span(),
                    "'SetToNext::..find(..)' takes one closure, the test each object the step finds must pass: '.find(|o| o.attr[2] == 1)'",
                ));
            }
        };
        let wildcard = |_: &V2Expr, arms: &[crate::v2::ast::MatchArm]| {
            arms.iter()
                .any(|a| matches!(a.pattern, crate::v2::ast::MatchPattern::Wildcard(_)))
        };
        if !crate::v2::lower::stmts_diverge_with(&else_body, &wildcard) {
            return Err(Error::at(
                span,
                format!(
                    "'let Some({name}) = ..find(..) else {{ ... }}' else-block must diverge (end with return, break, or continue)"
                ),
            ));
        }
        // The divergence check reads no raw code, whose jumps could leave the else-block
        // (`loop { raw { break; } }`) and run the code after the search with nothing found.
        if let Some(at) = first_raw(&else_body) {
            return Err(Error::at(
                at,
                format!(
                    "'let Some({name}) = ..find(..) else {{ ... }}' else-block holds raw code, which the check that it diverges cannot read: write the exit in '.antics'"
                ),
            ));
        }
        if crate::v2::lower::stmts_exit_loop_unlabelled(&else_body) {
            return Err(Error::at(
                span,
                format!(
                    "'let Some({name}) = ..find(..) else {{ ... }}' runs its else-block inside the search's loop, so a 'break' or 'continue' there would leave the search, not the loop around it: label that loop and name it ('break 'outer;')"
                ),
            ));
        }
        let Some((V2Stmt::Expr { expr: test, .. }, lead)) = body.split_last() else {
            return Err(Error::at(
                init.span(),
                "the closure of 'SetToNext::..find(..)' ends in the test each object must pass: '|o| o.attr[2] == 1', or '|o| { let r = o.room; r == 2 }'",
            ));
        };
        if let Some(at) = leaves_find_test(&body) {
            return Err(Error::at(
                at,
                "the closure of 'SetToNext::..find(..)' tests one object: it cannot leave the search ('return', '?', 'break', 'continue' or raw code that jumps)",
            ));
        }
        // The object under test is the search's place: the closure may not move the cursor
        // off it, or the search would return, or resume from, another object.
        if let Some(at) = lead
            .iter()
            .find(|s| moves_cursor(s, moving_fns))
            .map(stmt_span)
            .or_else(|| moves_cursor_expr(test, moving_fns).then(|| test.span()))
        {
            return Err(Error::at(
                at,
                "the closure of 'SetToNext::..find(..)' tests the object the search holds in the cursor, so it cannot move the cursor (a handle to another object, a step, a walk, or a call that moves it)",
            ));
        }
        let at = init.span();
        let first = V2Expr::MethodCall {
            span: at,
            receiver: Box::new(chain.clone()),
            method: if dest { FIRST_STACK_OBJ } else { FIRST }.to_owned(),
            type_args: Vec::new(),
            args: Vec::new(),
        };
        let (start, step) = first_step(&first)?;
        let handle = |name: String, is_mut: bool| V2Stmt::Let {
            span,
            name,
            tuple: None,
            ty: Some(V2Type::Object),
            init: V2Expr::Ident(span, CURSOR.to_owned()),
            slot: None,
            temp: None,
            is_mut,
        };
        let mut loop_body = vec![V2Stmt::If {
            span,
            cond: V2Expr::Unary {
                span,
                op: crate::v2::ast::V2UnaryOp::Not,
                inner: Box::new(step),
            },
            then_body: else_body,
            else_body: Vec::new(),
        }];
        // `|_| ..` binds no handle.
        if param != "_" {
            loop_body.push(handle(param, false));
        }
        loop_body.extend(lead.iter().cloned());
        loop_body.push(V2Stmt::If {
            span: test.span(),
            cond: test.clone(),
            then_body: vec![V2Stmt::Break {
                span: test.span(),
                label: None,
            }],
            else_body: Vec::new(),
        });
        out.push(start);
        out.push(V2Stmt::While {
            span,
            cond: V2Expr::Bool(span, true),
            cancel_on_abort: false,
            body: loop_body,
            label: None,
        });
        // `Some(_)` binds no handle.
        if name != "_" {
            out.push(handle(name, is_mut));
        }
    }
    *list = out;
    Ok(())
}

/// Where a `find` closure's body `body` may leave the search: a `return`, a `panic!()` (or
/// any other error exit), a `?` (a `try_lock()?` guard's too), a `break` / `continue` no loop
/// or block inside `body` owns, or raw code (whose jumps are not read).
fn leaves_find_test(body: &[V2Stmt]) -> Option<Span> {
    if crate::v2::lower::stmts_exit_loop(body) {
        return Some(stmt_span(&body[0]));
    }
    let mut at = first_raw(body);
    walk_stmts(body, &mut |s| {
        if let V2Stmt::Return { span, .. }
        | V2Stmt::ReturnError { span, .. }
        | V2Stmt::Guard {
            span,
            init:
                crate::v2::ast::GuardInit::TryLock {
                    on_locked: crate::v2::ast::OnLocked::Try,
                    ..
                },
            ..
        } = s
        {
            at = at.or(Some(*span));
        }
        for e in stmt_exprs(s) {
            walk_expr(e, &mut |x| {
                if let V2Expr::Try { span, .. } = x {
                    at = at.or(Some(*span));
                }
            });
        }
    });
    at
}

/// The first raw block in `body`, nested ones included.
fn first_raw(body: &[V2Stmt]) -> Option<Span> {
    let mut at = None;
    walk_stmts(body, &mut |s| {
        if let V2Stmt::RawAir { span, .. } = s {
            at = at.or(Some(*span));
        }
    });
    at
}

/// Rewrites each `Some(o: Object)` pattern of `list` (not of the lists nested in it) to the
/// condition and handle it stands for:
/// - `let Some(o: Object) = P else { E };` is `if !P { E } let o: Object = stack_obj;`, `E`
///   diverging;
/// - `if let Some(o: Object) = P { T } else { F }` is
///   `if P { let o: Object = stack_obj; T } else { F }`.
///
/// `P` is a builtin that leaves the object in the cursor ([`cursor_producer`]), so `o` names
/// the cursor as any handle does and costs nothing. A `match` ending `E` must have a `_` arm
/// to count as diverging here (the desugar sees no types).
pub(super) fn expand_option_handles(list: &mut Vec<V2Stmt>, moving_fns: &MovingFns) -> Result<()> {
    if !list.iter().any(|s| option_handle(s).is_some()) {
        return Ok(());
    }
    let mut out = Vec::with_capacity(list.len() + 1);
    for s in std::mem::take(list) {
        let Some((span, name, init)) = option_handle(&s) else {
            out.push(s);
            continue;
        };
        let (start, cond) = cursor_producer(span, name, init, moving_fns)?;
        let name = name.to_owned();
        let is_mut = mut_option_handle(&s);
        // `Some(_)` binds no handle.
        let handle = (name != "_").then(|| V2Stmt::Let {
            span,
            name: name.clone(),
            tuple: None,
            ty: Some(V2Type::Object),
            init: V2Expr::Ident(span, CURSOR.to_owned()),
            slot: None,
            temp: None,
            is_mut,
        });
        out.extend(start);
        match s {
            V2Stmt::LetSome { else_body, .. } => {
                let wildcard = |_: &V2Expr, arms: &[crate::v2::ast::MatchArm]| {
                    arms.iter()
                        .any(|a| matches!(a.pattern, crate::v2::ast::MatchPattern::Wildcard(_)))
                };
                if !crate::v2::lower::stmts_diverge_with(&else_body, &wildcard) {
                    return Err(Error::at(
                        span,
                        format!(
                            "'let Some({name}: Object) = ... else {{ ... }}' else-block must diverge (end with return, break, or continue)"
                        ),
                    ));
                }
                out.push(V2Stmt::If {
                    span,
                    cond: V2Expr::Unary {
                        span,
                        op: crate::v2::ast::V2UnaryOp::Not,
                        inner: Box::new(cond),
                    },
                    then_body: else_body,
                    else_body: Vec::new(),
                });
                out.extend(handle);
            }
            V2Stmt::IfLetSome {
                mut then_body,
                else_body,
                ..
            } => {
                if let Some(handle) = handle {
                    then_body.insert(0, handle);
                }
                out.push(V2Stmt::If {
                    span,
                    cond,
                    then_body,
                    else_body,
                });
            }
            _ => unreachable!("option_handle matches only LetSome and IfLetSome"),
        }
    }
    *list = out;
    Ok(())
}
