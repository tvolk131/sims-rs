//! `P.on(o)`: primitives that act on the cursor's object.

use super::*;

/// `.on(o)`: names the object a primitive acts on, which moves the cursor to it.
const ON: &str = "on";

/// The primitive a chain (without its `.on(o)` step) builds, when it acts on the cursor's
/// object ([`crate::prim_schema::Prim::targets_cursor`]): its name, for messages. Otherwise
/// why not, for the error.
fn cursor_target(e: &V2Expr, moving_fns: &MovingFns) -> std::result::Result<&'static str, String> {
    use crate::prim_schema::{op, prim};
    const NOT_A_TARGET: &str = "'.on(o)' names the object a primitive that acts on the cursor's object acts on: 'PushInteraction', 'Rel::from_me()' / 'Rel::to_me()', 'GoToRelative', 'Route', 'RunTreeByName', 'FindLocation', 'SpecialEffect', 'look_towards(0|2|3)' or 'notify_out_of_idle()'";
    let mut methods: Vec<(&str, &[CallArg])> = Vec::new();
    let mut cur = e;
    while let V2Expr::MethodCall {
        receiver,
        method,
        args,
        ..
    } = cur
    {
        methods.push((method, args));
        cur = receiver;
    }
    let V2Expr::Call { callee, args, .. } = cur else {
        return Err(NOT_A_TARGET.to_owned());
    };
    let mut ops = [0u8; 8];
    let (name, opcode) = match callee.as_ref() {
        V2Expr::Path(_, segs) => match segs.as_slice() {
            [noun, _] if noun == "PushInteraction" => ("PushInteraction", op::PUSH_INTERACTION),
            [noun, _] if noun == "GoToRelative" => ("GoToRelative", op::GO_TO_RELATIVE),
            [noun, _] if noun == "Route" => ("Route", op::GO_TO_ROUTING_SLOT),
            [noun, _] if noun == "RunTreeByName" => ("RunTreeByName", op::RUN_TREE_BY_NAME),
            [noun, _] if noun == "FindLocation" => ("FindLocation", op::FIND_LOCATION),
            [noun, _] if noun == "SpecialEffect" => ("SpecialEffect", op::SPECIAL_EFFECT),
            // `Rel::between(a, b)` names the cursor among its own arguments.
            [noun, ctor]
                if noun == "Rel" && (ctor == "from_me" || ctor == "to_me") && args.is_empty() =>
            {
                let legacy = methods.iter().any(|(m, _)| *m == "legacy");
                let mut flags = 0u8;
                for (m, a) in &methods {
                    match (*m, *a) {
                        ("neighborhood", _) => flags |= 2,
                        ("flags", [f]) => match f.value {
                            V2Expr::Int(_, f) => flags |= u8::try_from(f & 0xff).unwrap_or(0),
                            _ => {
                                return Err(
                                    "'Rel::..flags(f).on(o)' takes a literal 'f', which tells whether the cursor holds an object or a neighbor ID".to_owned(),
                                );
                            }
                        },
                        _ => {}
                    }
                }
                if legacy {
                    ops[4] = flags;
                } else {
                    ops[2] = flags;
                }
                if flags & 2 != 0 {
                    return Err(
                        "with the neighborhood's records ('.neighborhood()', flag 2) 'Rel' reads the cursor as a neighbor ID, not an object it acts on: move the cursor first ('stack_obj = n;')".to_owned(),
                    );
                }
                let opcode = if legacy {
                    op::OLD_RELATIONSHIP
                } else {
                    op::RELATIONSHIP
                };
                ("Rel", opcode)
            }
            _ => return Err(NOT_A_TARGET.to_owned()),
        },
        // A bare call: the call is the whole chain.
        V2Expr::Ident(_, n) if methods.is_empty() => {
            if moving_fns.may_move(n) {
                return Err(format!(
                    "'{n}' here calls the tree or function of that name, not the builtin, so '.on(o)' cannot name its object"
                ));
            }
            match (n.as_str(), args.as_slice()) {
                ("look_towards", [m]) => {
                    let V2Expr::Int(_, m) = m.value else {
                        return Err(
                            "'look_towards(m).on(o)' takes a literal mode 'm' (0, 2 or 3, which turn by the cursor's object)".to_owned(),
                        );
                    };
                    let m = u16::try_from(m).unwrap_or(u16::MAX);
                    ops[..2].copy_from_slice(&m.to_le_bytes());
                    ("look_towards", op::LOOK_TOWARDS)
                }
                ("notify_out_of_idle", []) => ("notify_out_of_idle", op::NOTIFY_IDLE),
                _ => return Err(NOT_A_TARGET.to_owned()),
            }
        }
        _ => return Err(NOT_A_TARGET.to_owned()),
    };
    if prim(opcode).is_some_and(|p| p.targets_cursor(&ops)) {
        Ok(name)
    } else {
        Err(NOT_A_TARGET.to_owned())
    }
}

/// The builder nouns whose primitive [`cursor_target`] may take: `.on(o)` names its object.
const TARGET_NOUNS: &[&str] = &[
    "PushInteraction",
    "GoToRelative",
    "Route",
    "Rel",
    "RunTreeByName",
    "FindLocation",
    "SpecialEffect",
];

/// Whether the chain `e` builds one of the primitives `.on(o)` may name the object of (by
/// name alone: `PlaySound`'s `.on(o)` is an operand of its own).
pub(crate) fn targets_by_name(e: &V2Expr) -> bool {
    let mut cur = e;
    while let V2Expr::MethodCall { receiver, .. } = cur {
        cur = receiver;
    }
    let V2Expr::Call { callee, .. } = cur else {
        return false;
    };
    match callee.as_ref() {
        V2Expr::Path(_, segs) => matches!(segs.as_slice(),
            [noun, _] if TARGET_NOUNS.contains(&noun.as_str())),
        V2Expr::Ident(_, n) => n == "look_towards" || n == "notify_out_of_idle",
        _ => false,
    }
}

/// Whether `e` is a `.on(o)` step of a primitive that acts on the cursor's object.
pub(super) fn is_on_step(e: &V2Expr, moving_fns: &MovingFns) -> bool {
    matches!(e, V2Expr::MethodCall { method, receiver, .. }
        if method == ON && cursor_target(receiver, moving_fns).is_ok())
}

/// The expression of `s` whose primitive a `.on(o)` step may name the object of: an expression
/// statement's, `let _ =`'s, an `if`'s whole condition, or a `return`'s value, under `!` and
/// `?`.
fn target_site(s: &mut V2Stmt) -> Option<&mut V2Expr> {
    fn under(e: &mut V2Expr) -> &mut V2Expr {
        match e {
            V2Expr::Unary {
                op: crate::v2::ast::V2UnaryOp::Not,
                inner,
                ..
            }
            | V2Expr::Try { inner, .. } => under(inner),
            other => other,
        }
    }
    match s {
        V2Stmt::Expr { expr: e, .. }
        | V2Stmt::If { cond: e, .. }
        | V2Stmt::Return { value: Some(e), .. } => Some(under(e)),
        V2Stmt::Let {
            name,
            init,
            tuple: None,
            slot: None,
            ..
        } if name == "_" => Some(under(init)),
        _ => None,
    }
}

/// [`target_site`] of a shared statement.
fn target_site_ref(s: &V2Stmt) -> Option<&V2Expr> {
    fn under(e: &V2Expr) -> &V2Expr {
        match e {
            V2Expr::Unary {
                op: crate::v2::ast::V2UnaryOp::Not,
                inner,
                ..
            }
            | V2Expr::Try { inner, .. } => under(inner),
            other => other,
        }
    }
    match s {
        V2Stmt::Expr { expr: e, .. }
        | V2Stmt::If { cond: e, .. }
        | V2Stmt::Return { value: Some(e), .. } => Some(under(e)),
        V2Stmt::Let {
            name,
            init,
            tuple: None,
            slot: None,
            ..
        } if name == "_" => Some(under(init)),
        _ => None,
    }
}

/// For the move `stack_obj = o;` right before `s`: the call at the root of the chain of `s`
/// whose primitive acts on the cursor's object, where `s` can name `o` with `.on(o)` instead
/// (the two statements are what that `s` desugars to): neither `o` nor the chain reads or
/// moves the cursor, the chain names none of `handles` (which read the cursor too), and the
/// chain has no `.on` yet.
#[must_use]
pub fn target_fold<'a>(
    o: &V2Expr,
    s: &'a V2Stmt,
    moving_fns: &MovingFns,
    handles: &BTreeSet<String>,
) -> Option<&'a V2Expr> {
    let e = target_site_ref(s)?;
    cursor_target(e, moving_fns).ok()?;
    if mentions_expr(o, CURSOR)
        || moves_cursor_expr(o, moving_fns)
        || mentions_expr(e, CURSOR)
        || moves_cursor_expr(e, moving_fns)
        || handles.iter().any(|h| mentions_expr(e, h))
    {
        return None;
    }
    let mut cur = e;
    while let V2Expr::MethodCall {
        receiver, method, ..
    } = cur
    {
        if method == ON {
            return None;
        }
        cur = receiver;
    }
    Some(cur)
}

/// Every name `members` and `bodies` bind as a cursor handle anywhere (`let o: Object`,
/// `Some(o: Object)`, a walk's binding, a tree's `#[stack_obj]` parameter): what
/// [`target_fold`] keeps out of a chain, without tracking scopes.
#[must_use]
pub fn handle_names(members: &[ObjectMember], bodies: &[&[V2Stmt]]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for m in members {
        if let ObjectMember::Tree(t) = m
            && let Some(i) = stack_obj_param(&t.params)
        {
            out.insert(t.params[i].name.clone());
        }
    }
    for body in bodies {
        walk_stmts(body, &mut |s| {
            if let Some((_, n, _)) = handle_let(s).or_else(|| option_handle(s)) {
                out.insert(n.to_owned());
            }
            if let V2Stmt::ForEach {
                binding,
                iter: crate::v2::ast::ForEachIter::SetToNext { .. },
                ..
            } = s
            {
                out.insert(binding.clone());
            }
        });
    }
    out
}

/// Takes the `.on(o)` step out of the chain `e`: its span, arguments and whether it had type
/// arguments.
fn take_on(e: &mut V2Expr) -> Option<(Span, Vec<CallArg>, bool)> {
    match e {
        V2Expr::MethodCall {
            span,
            receiver,
            method,
            args,
            type_args,
        } if method == ON => {
            let span = *span;
            let args = std::mem::take(args);
            let typed = !type_args.is_empty();
            let inner = std::mem::replace(receiver.as_mut(), V2Expr::Bool(span, false));
            *e = inner;
            Some((span, args, typed))
        }
        V2Expr::MethodCall { receiver, .. } => take_on(receiver),
        _ => None,
    }
}

/// The first operand of the primitive chain `e` (its constructor's and modifiers' arguments)
/// that runs code: a call, a block or a closure. A `&mut place` destination runs none, and nor
/// does the built-in conversion `T::from_raw(v)` (of an enum or bitflags type).
fn chain_operand_running_code(e: &V2Expr) -> Option<&V2Expr> {
    let runs_code = |v: &V2Expr| {
        let mut runs = false;
        walk_expr(v, &mut |x| {
            runs |= match x {
                V2Expr::Call { callee, .. } => !matches!(callee.as_ref(),
                    V2Expr::Path(_, segs) if matches!(segs.as_slice(), [_, m] if m == "from_raw")),
                V2Expr::MethodCall { .. } | V2Expr::Block { .. } | V2Expr::Closure { .. } => true,
                _ => false,
            };
        });
        runs
    };
    let mut cur = e;
    loop {
        match cur {
            V2Expr::MethodCall { receiver, args, .. } => {
                if let Some(a) = args.iter().find(|a| runs_code(&a.value)) {
                    return Some(&a.value);
                }
                cur = receiver;
            }
            V2Expr::Call { args, .. } => {
                return args.iter().map(|a| &a.value).find(|v| runs_code(v));
            }
            _ => return None,
        }
    }
}

/// Rewrites each statement of `list` (not of the lists nested in it) whose primitive names its
/// object with `.on(o)` to `stack_obj = o;` and the statement without the step. `outer` names
/// the handles bound around `list`; a handle (which reads the cursor) is no operand of such a
/// primitive, as its read would come after the move.
pub(super) fn expand_cursor_targets(
    list: &mut Vec<V2Stmt>,
    moving_fns: &MovingFns,
    outer: &BTreeSet<String>,
) -> Result<()> {
    let mut handles = outer.clone();
    let mut out: Vec<V2Stmt> = Vec::with_capacity(list.len());
    for mut s in std::mem::take(list) {
        let mut moved = None;
        if let Some(e) = target_site(&mut s)
            && targets_by_name(e)
            && let Some((span, args, typed)) = take_on(e)
        {
            let name = cursor_target(e, moving_fns).map_err(|why| Error::at(span, why))?;
            let [arg] = args.as_slice() else {
                return Err(Error::at(span, "'.on(o)' takes one object"));
            };
            if typed {
                return Err(Error::at(span, "'.on(o)' takes no type arguments"));
            }
            if let Some(h) = handles.iter().find(|h| mentions_expr(e, h)) {
                return Err(Error::at(
                    span,
                    format!(
                        "'{name}' reads its operands after '.on(o)' moves the cursor, so they cannot name the cursor handle '{h}': name its object with a value ('let x = {h};') first"
                    ),
                ));
            }
            if mentions_expr(&arg.value, CURSOR) || moves_cursor_expr(&arg.value, moving_fns) {
                return Err(Error::at(
                    arg.span,
                    format!(
                        "'.on(o)' moves the cursor to 'o' for '{name}': an 'o' that reads or moves the cursor is written as the move ('stack_obj = o;') before it"
                    ),
                ));
            }
            // A call there (a helper, a builtin such as `is_using_stack_obj()`) may read the
            // cursor without naming it, so the operands are values.
            if let Some(x) = chain_operand_running_code(e) {
                return Err(Error::at(
                    x.span(),
                    format!(
                        "'{name}' reads its operands after '.on(o)' moves the cursor, so they cannot call anything (which may read the cursor): bind that value first ('let x = ..;')"
                    ),
                ));
            }
            if mentions_expr(e, CURSOR) || moves_cursor_expr(e, moving_fns) || take_on(e).is_some()
            {
                return Err(Error::at(
                    span,
                    format!(
                        "'{name}' reads its operands after '.on(o)' moves the cursor, so they cannot read or move the cursor (or name another '.on')"
                    ),
                ));
            }
            moved = Some(V2Stmt::Assign {
                span,
                target: V2Expr::Ident(span, CURSOR.to_owned()),
                op: V2AssignOp::Set,
                value: arg.value.clone(),
                pad4: None,
            });
        }
        let mut stray = None;
        for e in stmt_exprs(&s) {
            walk_expr(e, &mut |x| {
                if stray.is_none() && is_on_step(x, moving_fns) {
                    stray = Some(x.span());
                }
            });
        }
        if let Some(at) = stray {
            return Err(Error::at(
                at,
                "'.on(o)' moves the cursor before its whole statement: write it on the primitive of an expression statement, 'let _ =', an 'if' or 'while' test's whole condition or a 'return's value (under '!' or '?'), or move the cursor first ('stack_obj = o;')",
            ));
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
