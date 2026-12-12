//! `for o in SetToNext::X(..)` walks and `#[stack_obj]` arguments.

use super::*;

/// Rewrites each `SetToNext` walk of `list` (not of the lists nested in it) to the step loop
/// it stands for: `['l:] for o in SetToNext::X(..) { B }` is
/// `stack_obj = 0; ['l:] while SetToNext::X(..).step() { let o: Object = stack_obj; B }`
/// (`.step(&mut stack_obj)` under `#[stack_obj]`, no handle for `for _`).
///
/// The step finds the object after the one the cursor holds, so the body cannot move the
/// cursor: the walk would go on from wherever it left it. Nor can it name a handle bound
/// outside it (`outer`, or before it in `list`), which the compiler restores to the cursor.
///
/// `for mut o in ..` binds `o` as a mutable handle (`let mut o: Object = stack_obj;`): the
/// body may move the cursor and reassign `o`, as long as every path that goes round leaves
/// the walk's object in `o` and the cursor ([`mut_walk::check`]).
pub(super) fn expand_cursor_walks(
    list: &mut Vec<V2Stmt>,
    moving_fns: &MovingFns,
    outer: &BTreeSet<String>,
    plain: &mut_walk::Locals,
) -> Result<()> {
    let is_walk = |s: &V2Stmt| {
        matches!(
            s,
            V2Stmt::ForEach {
                iter: crate::v2::ast::ForEachIter::SetToNext { .. },
                ..
            }
        )
    };
    if !list.iter().any(is_walk) {
        return Ok(());
    }
    let mut out = Vec::with_capacity(list.len() + 1);
    let mut bound = outer.clone();
    for s in std::mem::take(list) {
        if let Some((_, n, _)) = handle_let(&s).or_else(|| option_handle(&s)) {
            bound.insert(n.to_owned());
        }
        let V2Stmt::ForEach {
            span,
            binding,
            iter:
                crate::v2::ast::ForEachIter::SetToNext {
                    chain,
                    dest,
                    is_mut,
                },
            cancel_on_abort: _,
            mut body,
            else_body: _,
            label,
        } = s
        else {
            out.push(s);
            continue;
        };
        if binding == CURSOR || binding == "self" {
            return Err(Error::at(
                span,
                format!("a 'SetToNext' walk's binding cannot be named '{binding}'"),
            ));
        }
        if is_mut {
            mut_walk::check(span, &binding, &body, label.as_deref(), moving_fns, plain)?;
        } else if let Some(at) = body
            .iter()
            .find(|s| moves_cursor(s, moving_fns))
            .map(stmt_span)
        {
            return Err(Error::at(
                at,
                "this statement moves the cursor inside a 'SetToNext' walk, whose step goes on from the object the cursor holds: name the object with a value ('let x = stack_obj;') or walk with 'while'",
            ));
        }
        if let Some((at, h)) = body.iter().find_map(|s| {
            bound
                .iter()
                .find(|h| **h != binding && mentions(s, h))
                .map(|h| (stmt_span(s), h))
        }) {
            return Err(Error::at(
                at,
                format!(
                    "this statement names cursor handle '{h}' inside a 'SetToNext' walk, which puts '{h}' back in the cursor, and the walk's step goes on from the object the cursor holds: read what the walk needs from '{h}' before it ('let x = {h}.attr[1];'), or walk with 'while'"
                ),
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
        let cond = V2Expr::MethodCall {
            span,
            receiver: Box::new(chain),
            method: "step".to_owned(),
            type_args: Vec::new(),
            args,
        };
        if binding != "_" {
            body.insert(
                0,
                V2Stmt::Let {
                    span,
                    name: binding,
                    tuple: None,
                    ty: Some(V2Type::Object),
                    init: cursor(),
                    slot: None,
                    temp: None,
                    is_mut,
                },
            );
        }
        out.push(V2Stmt::Assign {
            span,
            target: cursor(),
            op: V2AssignOp::Set,
            value: V2Expr::Int(span, 0),
            pad4: None,
        });
        out.push(V2Stmt::While {
            span,
            cond,
            cancel_on_abort: false,
            body,
            label,
        });
    }
    *list = out;
    Ok(())
}

/// What `?` on a `SetToNext::..first()` does in a body: what it does on any `Option` there
/// (v3.3 Wave 7A-1, `lower/stmt/option_helper.rs`).
#[derive(Clone, Copy)]
pub(super) enum TryExit<'a> {
    /// A tree's body (a hook's, an interaction's, a guard's): the error exit, as `?` on a
    /// tree's call keeps there.
    Tree,
    /// An inline helper's, of this return type: `return None;` in one returning `Option`,
    /// refused in any other, as in Rust.
    Helper(Option<&'a V2Type>),
}

/// The expression of `s` at whose root (under `!`, `?` and `unsafe`) a call may pass a
/// `#[stack_obj]` argument other than the cursor, moved into it before `s`: an expression
/// statement's, a `let`'s initializer (not a `Some(o: Object)` handle's), an assignment's
/// value, an `if`'s whole condition, or a `return`'s value.
fn stack_obj_site(s: &mut V2Stmt) -> Option<&mut V2Expr> {
    fn under(e: &mut V2Expr) -> &mut V2Expr {
        match e {
            V2Expr::Unary {
                op: crate::v2::ast::V2UnaryOp::Not,
                inner,
                ..
            }
            | V2Expr::Try { inner, .. }
            | V2Expr::Unsafe { inner, .. } => under(inner),
            other => other,
        }
    }
    if option_handle(s).is_some() {
        return None;
    }
    match s {
        V2Stmt::Expr { expr: e, .. }
        | V2Stmt::If { cond: e, .. }
        | V2Stmt::Return { value: Some(e), .. }
        | V2Stmt::Assign { value: e, .. }
        | V2Stmt::Let {
            init: e,
            slot: None,
            temp: None,
            ..
        }
        | V2Stmt::LetSome { init: e, .. }
        | V2Stmt::IfLetSome { init: e, .. } => Some(under(e)),
        _ => None,
    }
}

/// Rewrites each statement of `list` (not of the lists nested in it) whose root call passes a
/// `#[stack_obj]` argument other than the cursor or a handle (`f(self.id, 3)?;`,
/// `self.f(self, ..)`) to the move `stack_obj = <arg>;` and the call passing the cursor, as
/// `.on(o)` does: the callee's frame inherits the caller's stack object, and the caller's cursor
/// stays on that object after the call (a move, which [`moves_cursor`] sees, so the handles
/// bound around it are restored after it). `outer` names the handles bound around `list`.
///
/// The argument is evaluated before the call's other operands, so it is a value (no call, no
/// `&mut`) that reads neither the cursor nor a handle, and the other operands (with the callee
/// or receiver and an assignment's target), which read the moved cursor, neither read nor move
/// it.
pub(super) fn expand_stack_obj_args(
    list: &mut Vec<V2Stmt>,
    callees: Callees<'_>,
    moving_fns: &MovingFns,
    outer: &BTreeSet<String>,
    live_after: &BTreeSet<String>,
) -> Result<()> {
    if !callees.hoist || callees.params.is_empty() {
        return Ok(());
    }
    // The handles each statement's successors in `list` name, to which `live_after` adds
    // those read after `list`.
    let mut names: BTreeSet<String> = outer.clone();
    for s in list.iter() {
        names.extend(handle_let(s).map(|(_, h, _)| h.to_owned()));
        names.extend(option_handle(s).map(|(_, h, _)| h.to_owned()));
    }
    // And the handles each statement reads itself: its call's operands (refused below) and
    // its own blocks (an `if`'s branches, a `let .. else`), which run after the move.
    let mut read_later = vec![BTreeSet::new(); list.len()];
    let mut read_here = vec![BTreeSet::new(); list.len()];
    let mut acc: BTreeSet<String> = live_after.clone();
    for (j, s) in list.iter().enumerate().rev() {
        read_later[j] = acc.clone();
        // A write (`h = E;` in a branch) defines the handle again rather than reading it.
        read_here[j] = names
            .iter()
            .filter(|h| reads_handle(s, h))
            .cloned()
            .collect();
        acc.extend(names.iter().filter(|h| mentions(s, h)).cloned());
    }
    let mut handles = outer.clone();
    let mut out: Vec<V2Stmt> = Vec::with_capacity(list.len());
    for (j, mut s) in std::mem::take(list).into_iter().enumerate() {
        let mut moved = None;
        let place = match &s {
            V2Stmt::Assign { target, .. } => Some(target.clone()),
            _ => None,
        };
        if let Some(e) = stack_obj_site(&mut s)
            && let Some((slot, name)) = callees.params.slot_of(e, callees.sim_caller)
            && let V2Expr::Call { args, .. } | V2Expr::MethodCall { args, .. } = &*e
            && !staged_tail(args)
            && let Some(k) = stack_obj_arg(args, &slot)
            && !(is_cursor(&args[k].value)
                || matches!(&args[k].value, V2Expr::Ident(_, n) if handles.contains(n)))
        {
            check_stack_obj_arg(e, k, &name, place.as_ref(), moving_fns, &handles)?;
            // A handle read after the move (in the statement's own blocks too) would be saved
            // before it and put back after it: a hidden local. The move is then the caller's
            // to write.
            if let Some(h) = handles
                .iter()
                .find(|h| read_later[j].contains(*h) || read_here[j].contains(*h))
            {
                return Err(Error::at(
                    args[k].span,
                    format!(
                        "'{name}' moves the cursor to its '#[stack_obj]' argument before the call, and the cursor handle '{h}' is read after it, which would save and restore it around the move: pass the object as a handle ('let o: Object = ..;'), or move the cursor first ('stack_obj = o;')"
                    ),
                ));
            }
            let (V2Expr::Call { args, .. } | V2Expr::MethodCall { args, .. }) = e else {
                unreachable!("a call has a '#[stack_obj]' slot");
            };
            let arg = &mut args[k];
            let span = arg.span;
            let value = std::mem::replace(&mut arg.value, V2Expr::Ident(span, CURSOR.to_owned()));
            moved = Some(V2Stmt::Assign {
                span,
                target: V2Expr::Ident(span, CURSOR.to_owned()),
                op: V2AssignOp::Set,
                value,
                pad4: None,
            });
        }
        if let Some((_, h, _)) = handle_let(&s) {
            handles.insert(h.to_owned());
        }
        if let V2Stmt::LetSome { .. } = s
            && let Some((_, h, _)) = option_handle(&s)
        {
            handles.insert(h.to_owned());
        }
        out.extend(moved);
        out.push(s);
    }
    *list = out;
    Ok(())
}

/// Whether `e` is a value: it calls nothing (a helper or builtin may read or move the cursor
/// without naming it), borrows nothing, and holds no block or closure.
fn is_value(e: &V2Expr) -> bool {
    let mut value = true;
    walk_expr(e, &mut |x| {
        value &= !matches!(
            x,
            V2Expr::Call { .. }
                | V2Expr::MethodCall { .. }
                | V2Expr::MutRef { .. }
                | V2Expr::Block { .. }
                | V2Expr::Closure { .. }
        );
    });
    value
}

/// [`expand_stack_obj_args`]'s checks of call `e`, whose argument `k` it moves into the cursor
/// first (`place` is an assignment's target, which reads the cursor after the move).
fn check_stack_obj_arg(
    e: &V2Expr,
    k: usize,
    name: &str,
    place: Option<&V2Expr>,
    moving_fns: &MovingFns,
    handles: &BTreeSet<String>,
) -> Result<()> {
    let (V2Expr::Call { args, .. } | V2Expr::MethodCall { args, .. }) = e else {
        return Ok(());
    };
    let arg = &args[k];
    if let V2Expr::Ident(_, n) = &arg.value
        && moving_fns
            .handle_names
            .as_ref()
            .is_some_and(|h| h.contains(n))
    {
        return Err(Error::at(
            arg.span,
            format!(
                "'{n}' names a cursor handle the body binds elsewhere, so this '#[stack_obj]' argument of '{name}' reads as no object: pass the handle in its scope, or rename the value"
            ),
        ));
    }
    let not_value = !is_value(&arg.value);
    let reads_cursor =
        |x: &V2Expr| mentions_expr(x, CURSOR) || handles.iter().any(|h| mentions_expr(x, h));
    if not_value || reads_cursor(&arg.value) {
        return Err(Error::at(
            arg.span,
            format!(
                "'{name}' moves the cursor to its '#[stack_obj]' argument before the call: an argument that calls, borrows, or reads the cursor (or a handle) is written as the move ('stack_obj = o;') before it"
            ),
        ));
    }
    // A tree call's `self` receiver names the callee, not a value.
    let operands = match e {
        V2Expr::Call { callee, .. } => vec![callee.as_ref()],
        V2Expr::MethodCall { receiver, .. } if !is_ident(receiver, "self") => {
            vec![receiver.as_ref()]
        }
        _ => Vec::new(),
    };
    let others = operands.into_iter().chain(place).chain(
        args.iter()
            .enumerate()
            .filter(|&(i, _)| i != k)
            .map(|(_, a)| &a.value),
    );
    // A call there (a helper, a builtin such as `is_using_stack_obj()`) may read the cursor
    // without naming it, so the operands are values.
    for x in others {
        if reads_cursor(x) || moves_cursor_expr(x, moving_fns) || !is_value(x) {
            return Err(Error::at(
                x.span(),
                format!(
                    "'{name}' moves the cursor to its '#[stack_obj]' argument before the call, so its other operands cannot read or move the cursor (or name a handle, or call anything): bind that value first ('let x = ..;')"
                ),
            ));
        }
    }
    Ok(())
}
