//! Body facts: jumps, entry objects, constant bool exits, void helper candidates, pure `if` tests and raw jumps.

use super::*;

/// Whether lowering keeps a Sim tree's `self` in a saved entry object (`__self_obj`), so that
/// `self` does not follow `stack_obj`: the body moves the cursor on purpose. A superset of
/// lowering's `ExplicitStackOps` builtins, found anywhere in the body (helpers are not
/// followed); taking more bodies only hides `stack_obj_clobber_after_self` findings. A
/// `CreateObject::new(..)..spawn()` counts as `spawn_into_stack()` does, but not as a value
/// (bound with a type other than `Object`, which restores the cursor after it), nor a typed
/// constructor's spawn.
pub(super) fn keeps_entry_object(body: &[V2Stmt]) -> bool {
    let mut values: Vec<Span> = Vec::new();
    walk_stmts(body, &mut |s| {
        let (ty, init) = match s {
            V2Stmt::LetSome { ty, init, .. } | V2Stmt::IfLetSome { ty, init, .. } => (ty, init),
            V2Stmt::Let {
                ty,
                init: V2Expr::Try { inner, .. },
                ..
            } => (ty, &**inner),
            _ => return,
        };
        if ty.as_ref().is_some_and(|t| *t != V2Type::Object) {
            values.push(init.span());
        }
    });
    any_expr(body, &mut |x| match x {
        V2Expr::Call { callee, .. } => ["find_best_object", "make_new_character"]
            .iter()
            .any(|n| is_ident(callee, n)),
        V2Expr::MethodCall { .. } => {
            sims_antics::v2::lower::extract_builder_chain(x).is_some_and(|c| {
                (c.noun == "SetToNext" && c.terminal == "step")
                    || (c.noun == "CreateObject" && c.terminal == "spawn_into_stack")
                    || (c.noun == "CreateObject"
                        && c.ctor == "new"
                        && c.terminal == "spawn"
                        && !values.contains(&x.span()))
            })
        }
        V2Expr::MutRef { inner, .. } => is_ident(inner, "stack_obj"),
        _ => false,
    })
}

/// The one value every exit of a `-> bool` body returns: `Some(true)` when each is `return
/// true;`, `Some(false)` when each is `return false;`. `None` when an exit could return
/// otherwise: a non-literal `return`, `panic!()`, a `?`, a `raw { }` block (whose `.air` may
/// leave by any edge), or an expression block or closure (whose `return` this walk does not
/// follow).
pub fn const_bool_exits(body: &[V2Stmt]) -> Option<bool> {
    let mut seen: Option<bool> = None;
    let mut ok = true;
    walk_stmts(body, &mut |s| match s {
        V2Stmt::Return {
            value: Some(V2Expr::Bool(_, b)),
            ..
        } => {
            ok &= seen.is_none_or(|v| v == *b);
            seen = Some(*b);
        }
        V2Stmt::Return { .. } | V2Stmt::ReturnError { .. } | V2Stmt::RawAir { .. } => ok = false,
        _ => {}
    });
    if !ok
        || any_expr(body, &mut |x| {
            matches!(
                x,
                V2Expr::Try { .. } | V2Expr::Block { .. } | V2Expr::Closure { .. }
            )
        })
    {
        return None;
    }
    seen
}

/// The [`VoidHelperCandidate`]s of `source`: each `-> bool` `#[bhav(id = N)]` fn of an object
/// whose every exit is `return true;` and whose name appears only as the callee of a call
/// statement (`f(..);`, `f(..)?;` or `let _ = f(..);`, each also as `self.f(..)`), never in a `raw { }` block (by name or
/// ID) and never with `no_trailing_return` or `empty`. Whether something outside the source
/// runs the tree (an interaction, a callback, a name table) is the lift's to rule out.
pub fn void_helper_candidates(source: &str) -> Vec<VoidHelperCandidate> {
    let (Ok(ast), Ok(toks)) = (parse_v2_file(source), tokenize(source)) else {
        return Vec::new();
    };
    void_helper_candidates_in(source, &ast, &toks)
}

/// [`void_helper_candidates`] of `source`, parsed as `ast` and lexed as `toks`.
pub(super) fn void_helper_candidates_in(
    source: &str,
    ast: &V2File,
    toks: &[sims_antics::v2::lexer::Token],
) -> Vec<VoidHelperCandidate> {
    let starts: Vec<usize> = std::iter::once(0)
        .chain(source.match_indices('\n').map(|(i, _)| i + 1))
        .collect();
    let off = |at: Span| -> Option<usize> {
        let o = starts.get(at.line.checked_sub(1)?)? + at.column.checked_sub(1)?;
        source.is_char_boundary(o).then_some(o)
    };
    // Lines holding a non-ASCII character: their columns may not be byte offsets.
    if !source.is_ascii() {
        return Vec::new();
    }
    let raw: Vec<&str> = toks
        .iter()
        .filter_map(|t| match &t.kind {
            TokenKind::RawBlock(code) => Some(code.as_str()),
            _ => None,
        })
        .collect();
    let in_raw = |word: &str| {
        raw.iter().any(|code| {
            code.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .any(|w| w == word)
        })
    };
    let close_of = |open: usize| {
        super::syntax::group_close(toks, open, &TokenKind::LParen, &TokenKind::RParen)
    };
    let is_kw = |k: usize, w: &str| matches!(toks.get(k).map(|t| &t.kind), Some(TokenKind::Ident(x)) if x == w);
    let stmt_start = |k: usize| {
        k.checked_sub(1).is_some_and(|p| {
            matches!(
                toks[p].kind,
                TokenKind::Semicolon | TokenKind::LBrace | TokenKind::RBrace
            )
        })
    };
    let mut out = Vec::new();
    for item in &ast.items {
        let V2Item::Object(o) = item else {
            continue;
        };
        for m in &o.members {
            let ObjectMember::Tree(t) = m else {
                continue;
            };
            let Some(id) = t.pinned_id else {
                continue;
            };
            if !matches!(t.ret, ReturnAbi::Bool)
                || t.frame
                    .as_ref()
                    .is_some_and(|f| f.no_trailing_return || f.empty)
                || const_bool_exits(&t.body) != Some(true)
                || in_raw(&t.ident)
                || in_raw(&id.to_string())
            {
                continue;
            }
            let mut edits = Vec::new();
            let mut tries = 0;
            let mut calls = 0;
            let mut decl = None;
            let mut ok = true;
            for (k, tok) in toks.iter().enumerate() {
                if !matches!(&tok.kind, TokenKind::Ident(n) if *n == t.ident) {
                    continue;
                }
                if is_kw(k.wrapping_sub(1), "fn") {
                    if decl.replace(k).is_some() {
                        ok = false;
                    }
                    continue;
                }
                let Some(close) = (toks.get(k + 1).map(|t| &t.kind) == Some(&TokenKind::LParen))
                    .then(|| close_of(k + 1))
                    .flatten()
                else {
                    ok = false;
                    break;
                };
                let next = toks.get(close + 1).map(|t| &t.kind);
                // The call's first token: `self` in `self.f(..)`, else the name. Another
                // receiver (`stack_obj.f(..)`) or a path is not a plain call.
                let head = match k.checked_sub(1).map(|p| &toks[p].kind) {
                    Some(TokenKind::Dot) if k >= 2 && is_kw(k - 2, "self") => k - 2,
                    Some(TokenKind::Dot | TokenKind::ColonColon) => {
                        ok = false;
                        break;
                    }
                    _ => k,
                };
                let Some(head_at) = off(toks[head].span) else {
                    ok = false;
                    break;
                };
                calls += 1;
                if stmt_start(head) && next == Some(&TokenKind::Semicolon) {
                    // `f(..);`
                } else if stmt_start(head)
                    && next == Some(&TokenKind::Question)
                    && toks.get(close + 2).map(|t| &t.kind) == Some(&TokenKind::Semicolon)
                {
                    let Some(q) = off(toks[close + 1].span) else {
                        ok = false;
                        break;
                    };
                    tries += 1;
                    edits.push(TextEdit {
                        start: q,
                        end: q + 1,
                        replacement: String::new(),
                    });
                } else if head >= 3
                    && is_kw(head - 3, "let")
                    && is_kw(head - 2, "_")
                    && toks[head - 1].kind == TokenKind::Assign
                    && stmt_start(head - 3)
                    && next == Some(&TokenKind::Semicolon)
                {
                    let Some(l) = off(toks[head - 3].span) else {
                        ok = false;
                        break;
                    };
                    edits.push(TextEdit {
                        start: l,
                        end: head_at,
                        replacement: String::new(),
                    });
                } else {
                    ok = false;
                    break;
                }
            }
            let Some(decl) = decl.filter(|_| ok) else {
                continue;
            };
            // `fn name(..) -> bool {`: the `-> bool` goes.
            let Some(close) = close_of(decl + 1) else {
                continue;
            };
            if toks.get(close + 1).map(|t| &t.kind) != Some(&TokenKind::Arrow)
                || !is_kw(close + 2, "bool")
                || toks.get(close + 3).map(|t| &t.kind) != Some(&TokenKind::LBrace)
            {
                continue;
            }
            let (Some(paren), Some(ty)) = (off(toks[close].span), off(toks[close + 2].span)) else {
                continue;
            };
            edits.push(TextEdit {
                start: paren + 1,
                end: ty + "bool".len(),
                replacement: String::new(),
            });
            // Each `return true;`: the last statement goes, the others are `return;`.
            let last = match t.body.last() {
                Some(V2Stmt::Return { span, .. }) => Some(*span),
                _ => None,
            };
            let mut returns_ok = true;
            walk_stmts(&t.body, &mut |s| {
                let V2Stmt::Return { span, .. } = s else {
                    return;
                };
                let k = toks
                    .partition_point(|x| (x.span.line, x.span.column) < (span.line, span.column));
                // A tail `true` ending the body (`..; true }`): it goes, with the space before it.
                if Some(*span) == last
                    && toks.get(k).is_some_and(|x| {
                        x.span == *span && matches!(&x.kind, TokenKind::Ident(w) if w == "true")
                    })
                    && toks.get(k + 1).map(|x| &x.kind) == Some(&TokenKind::RBrace)
                {
                    let prev = k
                        .checked_sub(1)
                        .filter(|&p| {
                            matches!(
                                toks[p].kind,
                                TokenKind::Semicolon | TokenKind::LBrace | TokenKind::RBrace
                            )
                        })
                        .and_then(|p| off(toks[p].span));
                    match (prev, off(toks[k].span)) {
                        (Some(prev), Some(v)) => edits.push(TextEdit {
                            start: prev + 1,
                            end: v + "true".len(),
                            replacement: String::new(),
                        }),
                        _ => returns_ok = false,
                    }
                    return;
                }
                let (Some(r), Some(v), Some(semi)) = (
                    toks.get(k)
                        .filter(|x| x.span == *span)
                        .and_then(|x| off(x.span)),
                    toks.get(k + 1)
                        .filter(|x| matches!(&x.kind, TokenKind::Ident(w) if w == "true"))
                        .and_then(|x| off(x.span)),
                    toks.get(k + 2)
                        .filter(|x| x.kind == TokenKind::Semicolon)
                        .and_then(|x| off(x.span)),
                ) else {
                    returns_ok = false;
                    return;
                };
                if Some(*span) == last
                    && let Some(prev) = k
                        .checked_sub(1)
                        .filter(|&p| {
                            matches!(
                                toks[p].kind,
                                TokenKind::Semicolon | TokenKind::LBrace | TokenKind::RBrace
                            )
                        })
                        .and_then(|p| off(toks[p].span))
                {
                    edits.push(TextEdit {
                        start: prev + 1,
                        end: semi + 1,
                        replacement: String::new(),
                    });
                } else {
                    edits.push(TextEdit {
                        start: r + "return".len(),
                        end: v + "true".len(),
                        replacement: String::new(),
                    });
                }
            });
            if !returns_ok {
                continue;
            }
            out.push(VoidHelperCandidate {
                id,
                at: toks[decl].span,
                name: t.ident.clone(),
                edits,
                tries,
                calls,
            });
        }
    }
    out
}

/// The span of the `if` ending `body`, unless `frame` adds no return of its own.
pub(super) fn tail_if(body: &[V2Stmt], frame: Option<&TreeFrame>) -> Option<Span> {
    if frame.is_some_and(|f| f.no_trailing_return || f.empty) {
        return None;
    }
    match body.last() {
        Some(V2Stmt::If { span, .. }) => Some(*span),
        _ => None,
    }
}

/// Whether an `if` condition is pure for `if_same_then_else`'s collapse: dropping its test
/// changes nothing but the test. Literals, names, the object's own cells, flag tests
/// (`.contains(..)`, whose flag may be a path), comparisons, logic and the arithmetic that cannot trap (no `/` or
/// `%`). No call, no `?`, no block, and no read that may trap or fault: not a path (an
/// `extern bcon` entry), not another object's cell (`stack_obj.attr[0]` with no stack
/// object), and not a `self` field where `self` is the stack object (a tree a Sim runs,
/// `object_tree` false). Cells read: `self.<field>` in an object's own tree, `my.attr[..]`,
/// and `temp`, `local` and `param` words.
pub(super) fn if_cond_is_pure(e: &V2Expr, object_tree: bool) -> bool {
    let pure = |e: &V2Expr| if_cond_is_pure(e, object_tree);
    match e {
        V2Expr::Int(..) | V2Expr::Bool(..) | V2Expr::Ident(..) => true,
        // `self.in_use` is data word 25, the lockout word: reading it wakes the object.
        V2Expr::Field { base, field, .. } => {
            object_tree && is_ident(base, "self") && field != "in_use"
        }
        // Not `my.attr[i]`: `my` may name a Sim, and a read past the attributes the running
        // object or Sim has faults.
        V2Expr::Index { base, index, .. } => {
            ["temp", "local", "param"].iter().any(|w| is_ident(base, w)) && pure(index)
        }
        V2Expr::Unary { inner, .. } | V2Expr::Unsafe { inner, .. } => pure(inner),
        V2Expr::Binary { op, lhs, rhs, .. } => {
            !matches!(op, V2BinOp::Div | V2BinOp::Mod) && pure(lhs) && pure(rhs)
        }
        V2Expr::MethodCall {
            receiver,
            method,
            args,
            ..
        } => {
            // A flag argument names its constant by path.
            method == "contains"
                && pure(receiver)
                && args
                    .iter()
                    .all(|a| matches!(a.value, V2Expr::Path(..)) || pure(&a.value))
        }
        _ => false,
    }
}

/// Whether a `separate_let_init` fold of `value` into its declaration would read a name it
/// must not: any of `names` (its own, or one the fold declares after it), anywhere in it
/// (closures and diverging blocks too), or raw `local[..]` when `pinned` (a `#[slot]` local
/// in the run, whose word a raw read may name).
pub(super) fn let_init_value_reads(value: &V2Expr, names: &[&str], pinned: bool) -> bool {
    let mut reads = false;
    walk_expr(value, &mut |e| match e {
        V2Expr::Ident(_, id) if names.contains(&id.as_str()) => reads = true,
        V2Expr::Index { base, .. } if pinned && is_ident(base, "local") => reads = true,
        V2Expr::Block { body, .. } | V2Expr::Closure { body, .. }
            if names.iter().any(|n| names_anywhere(body, n)) =>
        {
            reads = true;
        }
        _ => {}
    });
    reads
}

/// Whether folding `let [mut] x: T; x = value;` into `let [mut] x: T = value;` is guaranteed to
/// produce byte-for-byte identical compiled IFFs (no temp local allocated before `x`, and no
/// `lower_let`-only direct-destination fast path such as `if`/`match`/inlined calls).
///
/// Arithmetic lowers in place into a fresh `let`, but into an assigned local only when no step
/// can trap or fault partway (`can_lower_arith_in_place`), else through a scratch local. So
/// arithmetic counts only when no step can: no `/` or `%` but by a nonzero literal, no
/// `as i16` (whose staging differs), and operands that are literals, names or, where `self`
/// is the object itself (`object_tree`), `self` fields. Not a `bcon` entry, which may trap,
/// nor another object's cell (a `self` field in a tree a Sim runs is the stack object's),
/// whose read may fault.
pub(super) fn separate_let_init_same_bytes(ty: &V2Type, value: &V2Expr, object_tree: bool) -> bool {
    let is_safe_operand = |e: &V2Expr| match e {
        V2Expr::Int(..) | V2Expr::Ident(..) => true,
        V2Expr::Unary {
            op: V2UnaryOp::Neg,
            inner,
            ..
        } => matches!(inner.as_ref(), V2Expr::Int(..)),
        V2Expr::Field { base, .. } => object_tree && is_ident(base, "self"),
        _ => false,
    };
    fn is_simple_atom(e: &V2Expr) -> bool {
        match e {
            V2Expr::Int(..) | V2Expr::Bool(..) | V2Expr::Ident(..) | V2Expr::Path(..) => true,
            V2Expr::Unary {
                op: V2UnaryOp::Neg,
                inner,
                ..
            } => matches!(inner.as_ref(), V2Expr::Int(..)),
            V2Expr::Unary {
                op: V2UnaryOp::AsI16,
                inner,
                ..
            } => is_simple_atom(inner),
            V2Expr::Field { base, .. } => is_simple_atom(base),
            V2Expr::Index { base, index, .. } => is_simple_atom(base) && is_simple_atom(index),
            _ => false,
        }
    }
    fn is_simple_arith(e: &V2Expr, is_safe_operand: &dyn Fn(&V2Expr) -> bool) -> bool {
        match e {
            V2Expr::Unary {
                op: V2UnaryOp::Neg,
                inner,
                ..
            } => is_safe_operand(inner),
            V2Expr::Binary {
                op:
                    V2BinOp::Add
                    | V2BinOp::Sub
                    | V2BinOp::Mul
                    | V2BinOp::BitAnd
                    | V2BinOp::BitOr
                    | V2BinOp::BitXor,
                lhs,
                rhs,
                ..
            } => {
                (is_safe_operand(lhs) || is_simple_arith(lhs, is_safe_operand))
                    && is_safe_operand(rhs)
            }
            V2Expr::Binary {
                op: V2BinOp::Div | V2BinOp::Mod,
                lhs,
                rhs,
                ..
            } => {
                (is_safe_operand(lhs) || is_simple_arith(lhs, is_safe_operand))
                    && matches!(rhs.as_ref(), V2Expr::Int(_, v) if *v != 0)
            }
            _ => false,
        }
    }
    if matches!(ty, V2Type::Bool) {
        return matches!(value, V2Expr::Bool(..) | V2Expr::Ident(..));
    }
    if is_simple_atom(value) || is_simple_arith(value, &is_safe_operand) {
        return true;
    }
    if let V2Expr::Call { callee, args, .. } = value
        && matches!(callee.as_ref(), V2Expr::Ident(_, f) if f == "job_data")
        && args.iter().all(|a| is_simple_atom(&a.value))
    {
        return true;
    }
    false
}
