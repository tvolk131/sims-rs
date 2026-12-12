//! `stack_obj` facts: statements and expressions that may clobber the cursor, explicit stack operations and raw cursor moves.

use super::*;

pub(in crate::v2::lower) fn stmts_may_clobber_stack_obj(
    stmts: &[V2Stmt],
    env: &ObjectEnv<'_>,
    owner_mod: &str,
    allow_local_fns: bool,
    sim_name: Option<&str>,
    depth: usize,
) -> bool {
    if depth > MAX_INLINE_DEPTH {
        return true;
    }
    stmts.iter().any(|s| match s {
        // Rebinding the Sim name makes later `sim.x` reads foreign-object reads (stack_obj swaps)
        // that the field check below would otherwise treat as plain Sim reads.
        V2Stmt::Let { .. } | V2Stmt::LetSome { .. } | V2Stmt::IfLetSome { .. }
            if sim_name.is_some_and(|name| s.binds(name)) =>
        {
            true
        }
        V2Stmt::LetSome {
            init, else_body, ..
        } => {
            expr_may_clobber_stack_obj(init, env, owner_mod, allow_local_fns, sim_name, depth)
                || stmts_may_clobber_stack_obj(
                    else_body,
                    env,
                    owner_mod,
                    allow_local_fns,
                    sim_name,
                    depth,
                )
        }
        V2Stmt::Let { init, .. } => {
            expr_may_clobber_stack_obj(init, env, owner_mod, allow_local_fns, sim_name, depth)
        }
        V2Stmt::IfLetSome {
            init,
            then_body,
            else_body,
            ..
        } => {
            expr_may_clobber_stack_obj(init, env, owner_mod, allow_local_fns, sim_name, depth)
                || [then_body, else_body].into_iter().any(|body| {
                    stmts_may_clobber_stack_obj(
                        body,
                        env,
                        owner_mod,
                        allow_local_fns,
                        sim_name,
                        depth,
                    )
                })
        }
        V2Stmt::Assign {
            target: V2Expr::Ident(_, name),
            ..
        } if name == "stack_obj" => true,
        V2Stmt::Assign { target, value, .. } => {
            expr_may_clobber_stack_obj(target, env, owner_mod, allow_local_fns, sim_name, depth)
                || expr_may_clobber_stack_obj(
                    value,
                    env,
                    owner_mod,
                    allow_local_fns,
                    sim_name,
                    depth,
                )
        }
        V2Stmt::Block { body, .. } => {
            stmts_may_clobber_stack_obj(body, env, owner_mod, allow_local_fns, sim_name, depth)
        }
        V2Stmt::Guard { init, .. } => {
            init.exprs().into_iter().any(|e| {
                expr_may_clobber_stack_obj(e, env, owner_mod, allow_local_fns, sim_name, depth)
            }) || crate::v2::lower::specialize::stmt_bodies(s)
                .into_iter()
                .any(|b| {
                    stmts_may_clobber_stack_obj(b, env, owner_mod, allow_local_fns, sim_name, depth)
                })
        }
        V2Stmt::While { cond, body, .. } => {
            expr_may_clobber_stack_obj(cond, env, owner_mod, allow_local_fns, sim_name, depth)
                || stmts_may_clobber_stack_obj(
                    body,
                    env,
                    owner_mod,
                    allow_local_fns,
                    sim_name,
                    depth,
                )
        }
        V2Stmt::ForEach {
            iter: ForEachIter::Range { start, end, .. },
            body,
            ..
        } => {
            expr_may_clobber_stack_obj(start, env, owner_mod, allow_local_fns, sim_name, depth)
                || expr_may_clobber_stack_obj(end, env, owner_mod, allow_local_fns, sim_name, depth)
                || stmts_may_clobber_stack_obj(
                    body,
                    env,
                    owner_mod,
                    allow_local_fns,
                    sim_name,
                    depth,
                )
        }
        // An animation's step loop, as its `while` is.
        V2Stmt::ForEach {
            iter: ForEachIter::Anim(chain),
            body,
            ..
        } => {
            expr_may_clobber_stack_obj(chain, env, owner_mod, allow_local_fns, sim_name, depth)
                || stmts_may_clobber_stack_obj(
                    body,
                    env,
                    owner_mod,
                    allow_local_fns,
                    sim_name,
                    depth,
                )
        }
        V2Stmt::ForEach { .. } => true,
        V2Stmt::RawAir { code, .. } => raw_air_may_clobber_stack_obj(code),
        V2Stmt::If {
            cond,
            then_body,
            else_body,
            ..
        } => {
            expr_may_clobber_stack_obj(cond, env, owner_mod, allow_local_fns, sim_name, depth)
                || stmts_may_clobber_stack_obj(
                    then_body,
                    env,
                    owner_mod,
                    allow_local_fns,
                    sim_name,
                    depth,
                )
                || stmts_may_clobber_stack_obj(
                    else_body,
                    env,
                    owner_mod,
                    allow_local_fns,
                    sim_name,
                    depth,
                )
        }
        V2Stmt::Match {
            scrutinee, arms, ..
        } => {
            expr_may_clobber_stack_obj(scrutinee, env, owner_mod, allow_local_fns, sim_name, depth)
                || arms.iter().any(|a| {
                    stmts_may_clobber_stack_obj(
                        &a.body,
                        env,
                        owner_mod,
                        allow_local_fns,
                        sim_name,
                        depth,
                    )
                })
        }
        V2Stmt::Return { value: Some(e), .. } | V2Stmt::Expr { expr: e, .. } => {
            expr_may_clobber_stack_obj(e, env, owner_mod, allow_local_fns, sim_name, depth)
        }
        _ => false,
    })
}

/// Whether `expr` is `name.field` with `name` spelled like a BCON table, used as the base of a
/// longer place (`name.person[3]`, `name.neighbor.x`). Only a whole `Table.entry` reads a BCON
/// constant (an entry is a scalar), so such a place is a field of the local or parameter
/// `name`: a foreign object, reached through `stack_obj`.
fn field_of_bcon_named_handle(
    expr: &V2Expr,
    env: &ObjectEnv<'_>,
    owner_mod: &str,
    allow_local_fns: bool,
    sim_name: Option<&str>,
) -> bool {
    matches!(expr, V2Expr::Field { base, .. }
        if matches!(base.as_ref(), V2Expr::Ident(_, rname)
            if rname != "self"
                && rname != "stack_obj"
                && Some(rname.as_str()) != sim_name
                && env.is_bcon_table_name(owner_mod, rname, allow_local_fns)))
}

pub(in crate::v2::lower) fn expr_may_clobber_stack_obj(
    expr: &V2Expr,
    env: &ObjectEnv<'_>,
    owner_mod: &str,
    allow_local_fns: bool,
    sim_name: Option<&str>,
    depth: usize,
) -> bool {
    if depth > MAX_INLINE_DEPTH {
        return true;
    }
    match expr {
        V2Expr::Call { callee, args, .. } => {
            if let V2Expr::Ident(_, fname) = callee.as_ref() {
                if fname == "find_best_object" {
                    return true;
                }
                // `distance_to` points `stack_obj` at its target unless that already is it.
                if fname == "distance_to"
                    && env.lookup_fn(owner_mod, fname, allow_local_fns).is_none()
                {
                    let target_arg = if args.len() == 2 {
                        args.get(1)
                    } else {
                        args.first()
                    };
                    if !target_arg.is_some_and(
                        |a| matches!(&a.value, V2Expr::Ident(_, n) if n == "stack_obj"),
                    ) {
                        return true;
                    }
                }
                // So do `direction_to` and `direction_from`, whose target is the last argument,
                // unless a function or tree of that name is called instead (as lowering
                // resolves it: `TreeLowerer::direction_call`).
                if matches!(fname.as_str(), "direction_to" | "direction_from")
                    && env.lookup_fn(owner_mod, fname, allow_local_fns).is_none()
                    && !(allow_local_fns && env.trees.contains_key(fname.as_str()))
                    && !args.last().is_some_and(
                        |a| matches!(&a.value, V2Expr::Ident(_, n) if n == "stack_obj"),
                    )
                {
                    return true;
                }
                if matches!(
                    fname.as_str(),
                    "find_best_interaction" | "gosub_found_action"
                ) && env.lookup_fn(owner_mod, fname, allow_local_fns).is_none()
                {
                    return true;
                }
                if let Some((fmod, fdecl, is_local)) =
                    env.lookup_fn(owner_mod, fname, allow_local_fns)
                {
                    let fn_sim = fdecl
                        .params
                        .iter()
                        .find(|p| p.ty == V2Type::Sim)
                        .map(|p| p.name.as_str());
                    if stmts_may_clobber_stack_obj(
                        &fdecl.body,
                        env,
                        &fmod,
                        is_local,
                        fn_sim,
                        depth + 1,
                    ) || fdecl
                        .params
                        .iter()
                        // Only an omitted parameter's default runs (#565).
                        .skip(args.len())
                        .filter_map(|p| p.default.as_ref())
                        .any(|def_expr| {
                            expr_may_clobber_stack_obj(
                                def_expr,
                                env,
                                &fmod,
                                is_local,
                                fn_sim,
                                depth + 1,
                            )
                        })
                    {
                        return true;
                    }
                }
            }
            args.iter().any(|a| {
                expr_may_clobber_stack_obj(
                    &a.value,
                    env,
                    owner_mod,
                    allow_local_fns,
                    sim_name,
                    depth,
                )
            })
        }
        V2Expr::MethodCall {
            receiver,
            method,
            args,
            ..
        } => {
            if matches!(
                method.as_str(),
                "run_functional" | "run_functional_with_icon"
            ) {
                return true;
            }
            // `ITER.any(..)` / `ITER.find(..)` lower to the object loop, which moves the cursor
            // as a `for` over the iterator does.
            if crate::v2::lower::stmt::is_object_search(expr) {
                return true;
            }
            if let Some(chain) = extract_builder_chain(expr)
                && (chain.noun == "CreateObject"
                    || (chain.noun == "SetToNext"
                        && chain.terminal == "step"
                        && set_to_next_builder_steps_stack_obj(&chain))
                    || (chain.noun == "Distance"
                        && !chain.ctor_args.first().is_some_and(
                            |a| matches!(&a.value, V2Expr::Ident(_, n) if n == "stack_obj"),
                        )))
            {
                return true;
            }
            if matches!(receiver.as_ref(), V2Expr::Ident(_, r) if r == "self")
                && !is_self_builtin_method(method)
                && let Some((fmod, fdecl, is_local)) =
                    env.lookup_fn(owner_mod, method, allow_local_fns)
            {
                let fn_sim = fdecl
                    .params
                    .iter()
                    .find(|p| p.ty == V2Type::Sim)
                    .map(|p| p.name.as_str());
                if stmts_may_clobber_stack_obj(&fdecl.body, env, &fmod, is_local, fn_sim, depth + 1)
                    || fdecl
                        .params
                        .iter()
                        // Only an omitted parameter's default runs (#565).
                        .skip(args.len())
                        .filter_map(|p| p.default.as_ref())
                        .any(|def_expr| {
                            expr_may_clobber_stack_obj(
                                def_expr,
                                env,
                                &fmod,
                                is_local,
                                fn_sim,
                                depth + 1,
                            )
                        })
                {
                    return true;
                }
            }
            expr_may_clobber_stack_obj(receiver, env, owner_mod, allow_local_fns, sim_name, depth)
                || args.iter().any(|a| {
                    expr_may_clobber_stack_obj(
                        &a.value,
                        env,
                        owner_mod,
                        allow_local_fns,
                        sim_name,
                        depth,
                    )
                })
        }
        V2Expr::Index { base, index, .. } => {
            if let V2Expr::Field {
                base: root, field, ..
            } = base.as_ref()
                && let V2Expr::Ident(_, rname) = root.as_ref()
            {
                // Advertisement cells (scope 12 / 28 / 29) and the stack object's own cells
                // never switch `stack_obj` (`stack_obj` cannot be rebound as a name).
                let direct = (rname == "advert"
                    && matches!(field.as_str(), "delta" | "personality" | "minimum"))
                    || rname == "stack_obj";
                if direct {
                    return expr_may_clobber_stack_obj(
                        index,
                        env,
                        owner_mod,
                        allow_local_fns,
                        sim_name,
                        depth,
                    );
                }
                // A Sim tree's own Sim (`sim.attr[i]`, `sim.data[i]`) is `my.`, not a foreign
                // object reached through `stack_obj`.
                if matches!(field.as_str(), "attr" | "data")
                    && rname != "self"
                    && Some(rname.as_str()) != sim_name
                {
                    return true;
                }
            }
            if field_of_bcon_named_handle(base, env, owner_mod, allow_local_fns, sim_name) {
                return true;
            }
            expr_may_clobber_stack_obj(base, env, owner_mod, allow_local_fns, sim_name, depth)
                || expr_may_clobber_stack_obj(
                    index,
                    env,
                    owner_mod,
                    allow_local_fns,
                    sim_name,
                    depth,
                )
        }
        V2Expr::Field { base, .. } => {
            // Typed foreign object field access (`fridge.stock`, `plate.nutrition`, etc.) swaps `stack_obj`!
            // (Named BCON table entries such as `LampTuning.a` are plain constant reads.)
            if let V2Expr::Ident(_, rname) = base.as_ref()
                && rname != "self"
                && rname != "stack_obj"
                && Some(rname.as_str()) != sim_name
                && !env.is_bcon_table_name(owner_mod, rname, allow_local_fns)
            {
                return true;
            }
            if field_of_bcon_named_handle(base, env, owner_mod, allow_local_fns, sim_name) {
                return true;
            }
            expr_may_clobber_stack_obj(base, env, owner_mod, allow_local_fns, sim_name, depth)
        }
        // A `&mut stack_obj` borrow lets the callee write the running frame's stack object.
        V2Expr::MutRef { inner, .. } if matches!(inner.as_ref(), V2Expr::Ident(_, n) if n == "stack_obj") => {
            true
        }
        V2Expr::Deref { inner: base, .. }
        | V2Expr::MutRef { inner: base, .. }
        | V2Expr::Unary { inner: base, .. }
        | V2Expr::Unsafe { inner: base, .. }
        | V2Expr::Try { inner: base, .. } => {
            expr_may_clobber_stack_obj(base, env, owner_mod, allow_local_fns, sim_name, depth)
        }
        V2Expr::Binary { lhs, rhs, .. } => {
            expr_may_clobber_stack_obj(lhs, env, owner_mod, allow_local_fns, sim_name, depth)
                || expr_may_clobber_stack_obj(rhs, env, owner_mod, allow_local_fns, sim_name, depth)
        }
        V2Expr::Tuple(_, elems) | V2Expr::Array(_, elems) => elems.iter().any(|e| {
            expr_may_clobber_stack_obj(e, env, owner_mod, allow_local_fns, sim_name, depth)
        }),
        V2Expr::Match {
            scrutinee, arms, ..
        } => std::iter::once(scrutinee.as_ref())
            .chain(arms.iter().map(|a| &a.value))
            .any(|e| {
                expr_may_clobber_stack_obj(e, env, owner_mod, allow_local_fns, sim_name, depth)
            }),
        V2Expr::If {
            cond,
            then_value,
            else_value,
            ..
        } => [cond, then_value, else_value].iter().any(|e| {
            expr_may_clobber_stack_obj(e, env, owner_mod, allow_local_fns, sim_name, depth)
        }),
        V2Expr::Block { body, .. } | V2Expr::Closure { body, .. } => {
            stmts_may_clobber_stack_obj(body, env, owner_mod, allow_local_fns, sim_name, depth)
        }
        _ => false,
    }
}

impl ExplicitStackOps {
    /// Whether a tree body may leave the cursor resting on another object than the entry object:
    /// it steps it explicitly (as [`Self::default`] counts) or assigns `stack_obj` (directly,
    /// through a helper, or as `&mut stack_obj`). After `stack_obj = o;` a builtin that moves the
    /// cursor must put back `o`, not the entry object.
    pub(in crate::v2::lower) fn for_tree() -> Self {
        Self {
            assignments: true,
            ..Self::default()
        }
    }

    pub(in crate::v2::lower) fn in_stmts(
        &mut self,
        stmts: &[V2Stmt],
        env: &ObjectEnv<'_>,
        owner: &str,
        local: bool,
    ) -> bool {
        stmts.iter().any(|stmt| {
            // `let Some(x) = find_best_object(..) else {..}` puts the cursor back itself; only
            // its arguments can move it. Anywhere else (a condition, a bool value) Find Best
            // Object leaves the found object in `stack_obj`.
            let let_some_search = match stmt {
                V2Stmt::LetSome {
                    init: V2Expr::Call { callee, args, .. },
                    ..
                } if matches!(callee.as_ref(), V2Expr::Ident(_, n) if n == "find_best_object") => {
                    Some(args)
                }
                _ => None,
            };
            if self.assignments {
                if matches!(stmt, V2Stmt::Assign { target: V2Expr::Ident(_, n), .. } if n == "stack_obj")
                {
                    return true;
                }
                // Code a literal condition discards is never lowered (`check_discarded`).
                if let V2Stmt::If {
                    cond: V2Expr::Bool(_, taken),
                    then_body,
                    else_body,
                    ..
                } = stmt
                {
                    let body = if *taken { then_body } else { else_body };
                    return self.in_stmts(body, env, owner, local);
                }
            }
            // A raw block that may write the cursor leaves it there.
            if self.raw_writes
                && let V2Stmt::RawAir { code, .. } = stmt
                && crate::v2::lower::raw::raw_air_may_clobber_stack_obj(code)
            {
                return true;
            }
            if let Some(args) = let_some_search {
                return args.iter().any(|a| self.in_expr(&a.value, env, owner, local))
                    || crate::v2::lower::specialize::stmt_bodies(stmt)
                        .into_iter()
                        .any(|body| self.in_stmts(body, env, owner, local));
            }
            crate::v2::lower::specialize::stmt_exprs(stmt)
                .into_iter()
                .any(|expr| self.in_expr(expr, env, owner, local))
                || crate::v2::lower::specialize::stmt_bodies(stmt)
                    .into_iter()
                    .any(|body| self.in_stmts(body, env, owner, local))
        })
    }

    pub(in crate::v2::lower) fn in_expr(
        &mut self,
        expr: &V2Expr,
        env: &ObjectEnv<'_>,
        owner: &str,
        local: bool,
    ) -> bool {
        let mut found = false;
        let assignments = self.assignments;
        crate::v2::lower::specialize::visit_expr(expr, &mut |expr| {
            if found {
                return;
            }
            // `&mut stack_obj` hands the cursor to code that may write it.
            if assignments
                && let V2Expr::MutRef { inner, .. } = expr
                && matches!(inner.as_ref(), V2Expr::Ident(_, n) if n == "stack_obj")
            {
                found = true;
            } else if let Some(chain) = extract_builder_chain(expr) {
                if (chain.noun == "SetToNext"
                    && chain.terminal == "step"
                    && set_to_next_builder_steps_stack_obj(&chain))
                    || (chain.noun == "CreateObject" && chain.terminal == "spawn_into_stack")
                {
                    found = true;
                }
            } else if let V2Expr::Call { callee, args, .. } = expr
                && let V2Expr::Ident(_, name) = callee.as_ref()
            {
                found = self.in_call(name, args, env, owner, local);
            } else if let V2Expr::MethodCall {
                receiver,
                method,
                args,
                ..
            } = expr
                && matches!(receiver.as_ref(), V2Expr::Ident(_, r) if r == "self")
                && !is_self_builtin_method(method)
            {
                found = self.in_call(method, args, env, owner, local);
            }
        });
        found
    }

    pub(in crate::v2::lower) fn in_call(
        &mut self,
        name: &str,
        args: &[CallArg],
        env: &ObjectEnv<'_>,
        owner: &str,
        local: bool,
    ) -> bool {
        if local && env.trees.contains_key(name) {
            return false; // A separate BHAV frame has its own stack object.
        }
        if let Some((module, decl, is_local)) = env.lookup_fn(owner, name, local) {
            // Arguments bind positionally, so only the defaults of the parameters after the
            // last argument run (#565): a call that supplies one never evaluates its default.
            self.visited
                .insert((module.clone(), decl.name, is_local, args.len()))
                && (self.in_stmts(&decl.body, env, &module, is_local)
                    || decl
                        .params
                        .iter()
                        .skip(args.len())
                        .filter_map(|p| p.default.as_ref())
                        .any(|expr| self.in_expr(expr, env, &module, is_local)))
        } else {
            // Make New Character puts the new neighbor in the stack object on success. Find Best
            // Interaction selects the object it found for `gosub_found_action`; it counts only
            // as a reassignment, which keeps its pick across foreign reads without making the
            // tree explicit.
            name == "find_best_object"
                || (self.assignments && name == "find_best_interaction")
                || name == "make_new_character"
        }
    }
}

/// Whether the node `expr` itself (not its subexpressions) may move the cursor without
/// assigning it, as [`ExplicitStackOps`] counts for a call that is not one of the object's
/// trees or inline helpers (a tree runs in a frame of its own): a `SetToNext` step of the
/// cursor (or a `SetToNext::..first()` or `..find(..)`, which starts the cursor's search and
/// steps it), `CreateObject..spawn_into_stack()` (or a `CreateObject::new(..)..spawn()`,
/// which is it once `crate::v2::cursor` rewrites it), Find Best Object, Find Best Interaction and
/// Make New Character. For cursor handles (`crate::v2::cursor`).
pub(crate) fn node_moves_cursor_implicitly(expr: &V2Expr) -> bool {
    if crate::v2::cursor::object_option(expr) || crate::v2::cursor::set_find(expr).is_some() {
        return true;
    }
    if let Some(chain) = extract_builder_chain(expr) {
        return (chain.noun == "SetToNext"
            && chain.terminal == "step"
            && set_to_next_builder_steps_stack_obj(&chain))
            || (chain.noun == "CreateObject" && chain.terminal == "spawn_into_stack");
    }
    matches!(expr, V2Expr::Call { callee, .. }
        if matches!(callee.as_ref(), V2Expr::Ident(_, n)
            if matches!(n.as_str(), "find_best_object" | "find_best_interaction" | "make_new_character")))
}

/// Whether a `raw { .. }` block may write the cursor (for cursor handles).
pub(crate) fn raw_moves_cursor(code: &crate::v2::ast::RawCode) -> bool {
    crate::v2::lower::raw::raw_air_may_clobber_stack_obj(code)
}

/// Whether a `raw { .. }` block defines a jump label (another raw block may branch to), or
/// does not parse (for cursor handles: a save the compiler puts before it could be skipped).
pub fn raw_defines_label(code: &crate::v2::ast::RawCode) -> bool {
    match code.stmts() {
        Some(stmts) => {
            let mut labels = BTreeSet::new();
            crate::v2::lower::raw::collect_raw_air_labels(stmts, &mut labels);
            !labels.is_empty()
        }
        None => true,
    }
}

/// Whether raw `.air` code branches to a node by number (`-> true: 2`, a `Node` or `Raw`
/// target), or cannot be read: a branch that may land anywhere in the tree.
pub fn raw_jumps_by_number(code: &crate::v2::ast::RawCode) -> bool {
    use crate::ast::{Branches, Stmt, Target};
    fn by_number(b: &Branches) -> bool {
        [&b.on_true, &b.on_false]
            .iter()
            .any(|t| matches!(t, Target::Node(_) | Target::Raw(_)))
    }
    fn walk(stmts: &[Stmt]) -> bool {
        stmts.iter().any(|s| match s {
            Stmt::RawOp { branches, .. } => by_number(branches),
            Stmt::Primitive {
                branches: Some(b), ..
            }
            | Stmt::Call {
                branches: Some(b), ..
            } => by_number(b),
            Stmt::If {
                then_body,
                else_body,
                ..
            } => walk(then_body) || walk(else_body),
            Stmt::While { body, .. } | Stmt::Loop { body, .. } | Stmt::Block { body, .. } => {
                walk(body)
            }
            _ => false,
        })
    }
    code.stmts().is_none_or(walk)
}
