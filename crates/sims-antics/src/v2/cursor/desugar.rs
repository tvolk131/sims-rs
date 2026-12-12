//! The desugaring drivers: members, functions, guards, bodies and one statement block.

use super::*;

/// [`desugar_file`] for some of an object's members alone (an incremental build's reparsed
/// trees), with what it reads off the whole file ([`params_in_source`]).
pub(crate) fn desugar_members(members: &mut [ObjectMember], params: &CursorParams) -> Result<()> {
    crate::deep_stack::run(|| desugar_members_with(members, params))
}

pub(super) fn desugar_members_with(
    members: &mut [ObjectMember],
    params: &CursorParams,
) -> Result<()> {
    let _draw = crate::v2::temp_bindings::UserDrawGuard::set(params.user_draw);
    let _flags = crate::v2::temp_bindings::UserFlagTestGuard::set(params.user_flag_test);
    let _rel = crate::v2::temp_bindings::UserRelGuard::set(params.user_rel);
    let _place = crate::v2::temp_bindings::UserPlaceGuard::set(params.user_place);
    for m in members {
        match m {
            ObjectMember::Tree(t) => {
                let indexed = t.frame.as_ref().and_then(|f| f.kind) == Some(4);
                crate::v2::temp_bindings::refuse_skipped_stores(&t.body, indexed)?;
                if let Some(i) = stack_obj_param(&t.params) {
                    let p = t.params.remove(i);
                    t.cursor_param = true;
                    // The parameter is the cursor the tree is entered with.
                    t.body.insert(
                        0,
                        V2Stmt::Let {
                            span: p.span,
                            name: p.name,
                            tuple: None,
                            ty: Some(V2Type::Object),
                            init: V2Expr::Ident(p.span, CURSOR.to_owned()),
                            slot: None,
                            temp: None,
                            is_mut: p.is_mut,
                        },
                    );
                }
                let sim_caller = t.sim_binding.is_some();
                desugar_body_in(&mut t.body, params, sim_caller, !sim_caller, TryExit::Tree)?;
            }
            ObjectMember::ImplObject(i) => {
                for h in &mut i.hooks {
                    desugar_body(&mut h.body, params)?;
                }
            }
            // An interaction's or a functional's handlers are entered with a Sim.
            ObjectMember::Interaction(i) => {
                desugar_body_in(&mut i.run_body, params, true, false, TryExit::Tree)?;
                desugar_guard(i.guard.as_mut(), params)?;
            }
            ObjectMember::Functional(f) => {
                desugar_body_in(&mut f.body, params, true, false, TryExit::Tree)?;
                desugar_guard(f.guard.as_mut(), params)?;
            }
            ObjectMember::Fn(f) => desugar_fn(f, params)?,
            ObjectMember::ExternMod(e) => {
                for f in &mut e.fns {
                    f.params.retain(|p| p.slot != AbiParamSlot::StackObj);
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// An inline helper: its body, and the calls of its parameter defaults.
pub(super) fn desugar_fn(f: &mut crate::v2::ast::FnDecl, params: &CursorParams) -> Result<()> {
    let _draw = crate::v2::temp_bindings::UserDrawGuard::set(params.user_draw);
    let _flags = crate::v2::temp_bindings::UserFlagTestGuard::set(params.user_flag_test);
    let _rel = crate::v2::temp_bindings::UserRelGuard::set(params.user_rel);
    let _place = crate::v2::temp_bindings::UserPlaceGuard::set(params.user_place);
    crate::v2::temp_args::refuse_named_temps(&f.name, f.span, "an inline helper")?;
    for d in f.params.iter().filter_map(|p| p.default.as_ref()) {
        crate::v2::temp_args::refuse_staged_in(d, "a parameter default")?;
    }
    for d in f.params.iter_mut().filter_map(|p| p.default.as_mut()) {
        expand_spawn_tests(d)?;
    }
    let ret = f.return_type.clone();
    desugar_body_in(
        &mut f.body,
        params,
        false,
        false,
        TryExit::Helper(ret.as_ref()),
    )?;
    if !params.is_empty() {
        let strip = Strip {
            params,
            sim_caller: false,
        };
        for d in f.params.iter_mut().filter_map(|p| p.default.as_mut()) {
            strip.expr(d)?;
        }
    }
    Ok(())
}

/// A guard (entered with a Sim): a block body, or the calls of an expression body.
fn desugar_guard(
    guard: Option<&mut crate::v2::ast::GuardDecl>,
    params: &CursorParams,
) -> Result<()> {
    let kind = guard.map(|g| &mut g.kind);
    if let Some(crate::v2::ast::GuardBody::Expr(e)) = &kind {
        crate::v2::temp_args::refuse_staged_in(e, "an expression guard")?;
    }
    match kind {
        Some(crate::v2::ast::GuardBody::Block(b)) => {
            desugar_body_in(b, params, true, false, TryExit::Tree)
        }
        Some(crate::v2::ast::GuardBody::Expr(e)) if !params.is_empty() => Strip {
            params,
            sim_caller: true,
        }
        .expr(e),
        _ => Ok(()),
    }
}

/// One body: its handles, then its calls' `#[stack_obj]` arguments.
fn desugar_body(body: &mut Vec<V2Stmt>, params: &CursorParams) -> Result<()> {
    desugar_body_in(body, params, false, false, TryExit::Tree)
}

/// [`desugar_body`] of a tree entered with a Sim (`sim_caller`) or not. Its `let` bindings
/// first meet the mutability rule ([`crate::v2::analysis::check_body_mutability`]), which reads
/// the body as written: in every build but the lifter's intermediate ones
/// ([`crate::v2::LiftSyntaxGuard`]), whose last pass gives each `let` the `mut` the rule asks
/// before its final build, which keeps the rule.
fn desugar_body_in(
    body: &mut Vec<V2Stmt>,
    params: &CursorParams,
    sim_caller: bool,
    hoist: bool,
    try_exit: TryExit<'_>,
) -> Result<()> {
    if !crate::v2::lift_syntax_allowed() {
        crate::v2::analysis::check_body_mutability(body)?;
    }
    let mut by_number = None;
    walk_stmts(body, &mut |s| {
        if let V2Stmt::RawAir { code, span } = s
            && crate::v2::lower::raw_jumps_by_number(code)
        {
            by_number = by_number.or(Some(*span));
        }
    });
    let mut names = Spills {
        taken: body_names(body),
        next: 0,
        by_number,
    };
    let moving_fns = params.moving_fns.with_handles_of(body);
    let plain = plain_locals(body);
    let callees = Callees {
        params,
        sim_caller,
        hoist,
        try_exit,
        plain: &plain,
    };
    desugar_block(
        body,
        &mut names,
        callees,
        &moving_fns,
        &BTreeSet::new(),
        &BTreeSet::new(),
        Observers::default(),
    )?;
    if !params.is_empty() {
        Strip { params, sim_caller }.block(body)?;
    }
    Ok(())
}

/// Rewrites each `while` of `list` (not of the lists nested in it) whose test needs a
/// statement before it, as an `if` does, to the loop it stands for (v3.3 Wave 9C-1):
/// `['l:] while C { B }` is `['l:] loop { if !C { break; } B }`, whose `if` the passes after
/// this one take as any other. The test is a `.on(o)` primitive (under `!`), which moves the
/// cursor first ([`expand_cursor_targets`]), or has a `SetToNext::..first()` test as its first
/// operand, which starts the search first ([`expand_first_finds`]). The statement then runs
/// before each test, as the loop's first statement, after a `continue` too, which is what the
/// `loop` spelling runs. `!C` drops a leading `!` and flips a `first()` test (`.is_some()` /
/// `.is_none()`), so it is the `if` that loop is written with. A `cancel_on_abort` loop is
/// left as it is.
fn expand_staged_while_heads(list: &mut [V2Stmt], moving_fns: &MovingFns) {
    for s in list.iter_mut() {
        let V2Stmt::While {
            span,
            cond,
            cancel_on_abort: false,
            body,
            ..
        } = s
        else {
            continue;
        };
        if !staged_head(cond, moving_fns) {
            continue;
        }
        let span = *span;
        let test = std::mem::replace(cond, V2Expr::Bool(span, true));
        body.insert(
            0,
            V2Stmt::If {
                span,
                cond: negate_head(test),
                then_body: vec![V2Stmt::Break { span, label: None }],
                else_body: Vec::new(),
            },
        );
    }
}

/// Whether a `while` test needs a statement before it ([`expand_staged_while_heads`]).
fn staged_head(cond: &V2Expr, moving_fns: &MovingFns) -> bool {
    let mut on = cond;
    while let V2Expr::Unary {
        op: crate::v2::ast::V2UnaryOp::Not,
        inner,
        ..
    } = on
    {
        on = inner;
    }
    let mut cur = on;
    while let V2Expr::MethodCall { receiver, .. } = cur {
        if is_on_step(cur, moving_fns) {
            return targets_by_name(on);
        }
        cur = receiver;
    }
    let mut first = cond;
    loop {
        match first {
            V2Expr::Unary {
                op: crate::v2::ast::V2UnaryOp::Not,
                inner,
                ..
            }
            | V2Expr::Unsafe { inner, .. } => first = inner,
            V2Expr::Binary {
                op: V2BinOp::And | V2BinOp::Or,
                lhs,
                ..
            } => first = lhs,
            _ => break,
        }
    }
    first_test(first)
}

/// Whether `e` is `SetToNext::..first().is_some()` / `.is_none()`.
fn first_test(e: &V2Expr) -> bool {
    matches!(e, V2Expr::MethodCall { receiver, method, args, type_args, .. }
        if args.is_empty()
            && type_args.is_empty()
            && matches!(method.as_str(), "is_some" | "is_none")
            && first_find(receiver).is_some())
}

/// `!cond` for [`expand_staged_while_heads`]: a leading `!` dropped, a `first()` test
/// flipped, any other test under `!`.
fn negate_head(mut cond: V2Expr) -> V2Expr {
    if first_test(&cond)
        && let V2Expr::MethodCall { method, .. } = &mut cond
    {
        let flipped = if method == "is_some" {
            "is_none"
        } else {
            "is_some"
        };
        flipped.clone_into(method);
        return cond;
    }
    match cond {
        V2Expr::Unary {
            op: crate::v2::ast::V2UnaryOp::Not,
            inner,
            ..
        } => *inner,
        other => V2Expr::Unary {
            span: other.span(),
            op: crate::v2::ast::V2UnaryOp::Not,
            inner: Box::new(other),
        },
    }
}

/// Rewrites the handles bound in `list` and in every list nested in it. `outer` names the
/// handles of the enclosing lists bound before it.
///
/// Nested lists go first, then this list's handles last to first: a handle's rest of block
/// then holds only the cursor spellings of the handles bound after it, whose cursor moves it
/// sees as moves (and a later handle of the same name has already taken its own uses). A use
/// of a handle bound before it (here or in an enclosing list), which the compiler puts back
/// in the cursor when that handle is rewritten, is a move too.
fn desugar_block(
    list: &mut Vec<V2Stmt>,
    spills: &mut Spills,
    callees: Callees<'_>,
    moving_fns: &MovingFns,
    outer: &BTreeSet<String>,
    live_after: &BTreeSet<String>,
    after: Observers,
) -> Result<()> {
    expand_staged_while_heads(list, moving_fns);
    // A `find`'s test becomes statements of its loop, where its `#[temp(N)]` bindings live.
    expand_find_lets(list, moving_fns)?;
    crate::v2::temp_bindings::expand_temp_bindings(list)?;
    crate::v2::temp_args::expand_staged_temps(list)?;
    expand_first_finds(list, callees.try_exit)?;
    expand_cursor_targets(list, moving_fns, outer)?;
    expand_stack_obj_args(list, callees, moving_fns, outer, live_after)?;
    expand_cursor_walks(list, moving_fns, outer, callees.plain)?;
    expand_option_handles(list, moving_fns)?;
    let mut bound = outer.clone();
    // What each statement observes, decided once for the list, before its nested lists are
    // rewritten ([`Observers::nested`]).
    let flags: Vec<ObserverFlags> = list.iter().map(ObserverFlags::of).collect();
    for i in 0..list.len() {
        // The handles bound around a nested list that are read after it ends: from the
        // statement holding it on (a loop runs it again), or after `list`.
        let live: BTreeSet<String> = bound
            .iter()
            .filter(|h| live_after.contains(*h) || list[i..].iter().any(|t| mentions(t, h)))
            .cloned()
            .collect();
        let nested = after.nested(&flags, i);
        for b in handle_blocks_mut(&mut list[i]) {
            desugar_block(b, spills, callees, moving_fns, &bound, &live, nested)?;
        }
        if let Some((_, name, _)) = handle_let(&list[i]) {
            bound.insert(name.to_owned());
        }
    }
    let mut i = list.len();
    while i > 0 {
        i -= 1;
        if handle_let(&list[i]).is_some() {
            allocate_handle(list, i, spills, moving_fns, outer, after)?;
        }
    }
    Ok(())
}
