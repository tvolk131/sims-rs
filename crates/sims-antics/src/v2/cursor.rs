//! Compiler-managed cursor handles (v3.0 Stage 2B).
//!
//! Most primitives address one object through the frame's stack-object register, the cursor
//! (`stack_obj`). Two forms name the object the cursor holds without naming the register:
//!
//! - `let o: Object = E;` moves the cursor to `E` and names it `o` for the rest of the block:
//!   `o.attr[3] = 1;`, `o.refresh();`, `if o.in_use == 0 { .. }`, `self.f(o)`.
//! - `#[stack_obj] o: Object` on a `#[bhav] fn` (or `extern mod` fn) parameter names the
//!   object the callee is entered with: a frame inherits its caller's stack object, so the
//!   caller passes the object its cursor holds (`self.f(o)` with `o` a handle, a `#[stack_obj]`
//!   parameter of its own, or `stack_obj`) and the call takes no operand for it.
//!
//! A handle is a name for the register, not a word of its own: [`desugar_file`] rewrites
//! each to the cursor before lowering (`let o: Object = E;` is `stack_obj = E;`, `o` reads as
//! `stack_obj`, and a `#[stack_obj]` parameter and its argument go), so a handle builds
//! exactly the nodes the cursor spelling builds. The compiler owns the register while a
//! handle names it: a statement before the handle's last use that moves the cursor (an
//! assignment to `stack_obj`, a `&mut stack_obj` destination, another handle, an object loop,
//! a raw block that names it) is bracketed by a save and a restore
//! (`let __cursor_o_N = stack_obj; .. stack_obj = __cursor_o_N;`). Calls never move it: the
//! callee's frame has a stack object of its own.
//!
//! A handle is immutable and is not shadowed in its block. There is no `#[ret(stack_obj)]`:
//! a returning frame's stack object goes with the frame (the caller's frame keeps its own),
//! so a tree cannot hand an object back in the cursor (`#[ret(temp = N)] -> ObjectId` does).

use std::collections::{BTreeMap, BTreeSet};

use crate::error::{Error, Result, Span};
use crate::v2::ast::{
    AbiParamSlot, CallArg, ObjectMember, V2AssignOp, V2Expr, V2File, V2Item, V2Stmt, V2Type,
};
use crate::v2::lint::{stmt_exprs, walk_expr, walk_stmts};

/// The cursor register's name.
pub(crate) const CURSOR: &str = "stack_obj";

/// The callables of one file that take a `#[stack_obj]` parameter: each one's position among
/// its value parameters and their count (the argument is found from the end of the call's
/// arguments, after any Sim and context arguments).
#[derive(Debug, Default, Clone)]
pub(crate) struct CursorParams {
    /// `#[bhav] fn` trees by call identifier (`self.f(..)`, `f(..)`).
    trees: BTreeMap<String, (usize, usize)>,
    /// `extern mod` fns by `(module, name)` (`module::name(..)`).
    externs: BTreeMap<(String, String), (usize, usize)>,
    /// The file's inline helpers (`fn`, lowered in place) that may move the cursor.
    moving_fns: BTreeSet<String>,
}

impl CursorParams {
    /// Notes which of `fns` (a file's inline helpers) may move the cursor, through each other
    /// too (to a fixed point).
    fn note_fns(&mut self, fns: &[&crate::v2::ast::FnDecl]) {
        loop {
            let before = self.moving_fns.len();
            for f in fns {
                if !self.moving_fns.contains(&f.name)
                    && f.body.iter().any(|s| moves_cursor(s, &self.moving_fns))
                {
                    self.moving_fns.insert(f.name.clone());
                }
            }
            if self.moving_fns.len() == before {
                break;
            }
        }
    }

    /// The file's inline helpers that may move the cursor.
    pub(crate) fn moving_fns(&self) -> &BTreeSet<String> {
        &self.moving_fns
    }

    fn is_empty(&self) -> bool {
        self.trees.is_empty() && self.externs.is_empty()
    }

    fn note_members(&mut self, members: &[ObjectMember]) {
        for m in members {
            match m {
                ObjectMember::Tree(t) => {
                    if let Some(i) = stack_obj_param(&t.params) {
                        self.trees.insert(t.ident.clone(), (i, t.params.len()));
                    }
                }
                ObjectMember::ExternMod(e) => {
                    for f in &e.fns {
                        if let Some(i) = stack_obj_param(&f.params) {
                            self.externs
                                .insert((e.name.clone(), f.name.clone()), (i, f.params.len()));
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

fn stack_obj_param(params: &[crate::v2::ast::AbiParam]) -> Option<usize> {
    params.iter().position(|p| p.slot == AbiParamSlot::StackObj)
}

/// Rewrites every cursor handle of `file` to the cursor (see the module docs).
pub(crate) fn desugar_file(file: &mut V2File) -> Result<()> {
    let params = file_params(file);
    for item in &mut file.items {
        match item {
            V2Item::Object(o) => desugar_members_with(&mut o.members, &params)?,
            V2Item::Template(t) => desugar_members_with(&mut t.members, &params)?,
            V2Item::Fn(f) => desugar_body(&mut f.body, &params)?,
            V2Item::ExternMod(e) => {
                for f in &mut e.fns {
                    f.params.retain(|p| p.slot != AbiParamSlot::StackObj);
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// The inline helpers (`fn`) a file declares, at the top level and in its objects and
/// templates.
fn file_fns(file: &V2File) -> Vec<&crate::v2::ast::FnDecl> {
    let mut out = Vec::new();
    for item in &file.items {
        match item {
            V2Item::Fn(f) => out.push(f),
            V2Item::Object(o) => out.extend(member_fns(&o.members)),
            V2Item::Template(t) => out.extend(member_fns(&t.members)),
            _ => {}
        }
    }
    out
}

fn member_fns(members: &[ObjectMember]) -> impl Iterator<Item = &crate::v2::ast::FnDecl> {
    members.iter().filter_map(|m| match m {
        ObjectMember::Fn(f) => Some(f),
        _ => None,
    })
}

/// What [`desugar_file`] reads off the whole of `source` (its `#[stack_obj]` signatures and
/// the inline helpers that may move the cursor; empty when it does not parse), for
/// [`desugar_members`].
pub(crate) fn params_in_source(source: &str) -> CursorParams {
    let Ok(file) = crate::v2::parser::parse_v2_file(source) else {
        return CursorParams::default();
    };
    file_params(&file)
}

fn file_params(file: &V2File) -> CursorParams {
    let mut params = CursorParams::default();
    params.note_fns(&file_fns(file));
    for item in &file.items {
        match item {
            V2Item::Object(o) => params.note_members(&o.members),
            V2Item::Template(t) => params.note_members(&t.members),
            V2Item::ExternMod(e) => {
                for f in &e.fns {
                    if let Some(i) = stack_obj_param(&f.params) {
                        params
                            .externs
                            .insert((e.name.clone(), f.name.clone()), (i, f.params.len()));
                    }
                }
            }
            _ => {}
        }
    }
    params
}

/// [`desugar_file`] for some of a file's members alone (an incremental build's reparsed
/// trees), with what it reads off the whole file ([`params_in_source`]).
pub(crate) fn desugar_members(members: &mut [ObjectMember], params: &CursorParams) -> Result<()> {
    desugar_members_with(members, params)
}

fn desugar_members_with(members: &mut [ObjectMember], params: &CursorParams) -> Result<()> {
    for m in members {
        match m {
            ObjectMember::Tree(t) => {
                if let Some(i) = stack_obj_param(&t.params) {
                    let p = t.params.remove(i);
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
                        },
                    );
                }
                desugar_body(&mut t.body, params)?;
            }
            ObjectMember::ImplObject(i) => {
                for h in &mut i.hooks {
                    desugar_body(&mut h.body, params)?;
                }
            }
            ObjectMember::Interaction(i) => {
                desugar_body(&mut i.run_body, params)?;
                if let Some(g) = &mut i.guard
                    && let crate::v2::ast::GuardBody::Block(b) = &mut g.kind
                {
                    desugar_body(b, params)?;
                }
            }
            ObjectMember::Functional(f) => {
                desugar_body(&mut f.body, params)?;
                if let Some(g) = &mut f.guard
                    && let crate::v2::ast::GuardBody::Block(b) = &mut g.kind
                {
                    desugar_body(b, params)?;
                }
            }
            ObjectMember::Fn(f) => desugar_body(&mut f.body, params)?,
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

/// One body: its handles, then its calls' `#[stack_obj]` arguments.
fn desugar_body(body: &mut Vec<V2Stmt>, params: &CursorParams) -> Result<()> {
    let mut fresh = 0usize;
    desugar_block(body, &mut fresh, &params.moving_fns)?;
    if !params.is_empty() {
        strip_block(body, params)?;
    }
    Ok(())
}

/// The statement lists nested in `s`, mutably (closure bodies left out: a handle is bound in
/// a statement list).
fn blocks_mut(s: &mut V2Stmt) -> Vec<&mut Vec<V2Stmt>> {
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
        V2Stmt::WithLock { body, .. }
        | V2Stmt::Defer { body, .. }
        | V2Stmt::While { body, .. }
        | V2Stmt::Block { body, .. } => vec![body],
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
        _ => Vec::new(),
    }
}

/// The statement lists nested in `s` that a handle may be bound in (closure bodies left out).
pub(crate) fn stmt_lists(s: &V2Stmt) -> Vec<&[V2Stmt]> {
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
        V2Stmt::WithLock { body, .. }
        | V2Stmt::Defer { body, .. }
        | V2Stmt::While { body, .. }
        | V2Stmt::Block { body, .. } => vec![body],
        V2Stmt::ForEach {
            body, else_body, ..
        } => std::iter::once(body.as_slice())
            .chain(else_body.as_deref())
            .collect(),
        V2Stmt::Match { arms, .. } => arms.iter().map(|a| a.body.as_slice()).collect(),
        V2Stmt::LetSome { else_body, .. } => vec![else_body],
        _ => Vec::new(),
    }
}

fn is_cursor(e: &V2Expr) -> bool {
    matches!(e, V2Expr::Ident(_, n) if n == CURSOR)
}

/// Whether `s` (nested statements included) names `name` as an identifier.
fn mentions(s: &V2Stmt, name: &str) -> bool {
    let list = std::slice::from_ref(s);
    let mut found = false;
    walk_stmts(list, &mut |st| {
        for e in stmt_exprs(st) {
            walk_expr(e, &mut |x| {
                found |= matches!(x, V2Expr::Ident(_, n) if n == name)
            });
        }
    });
    found
}

fn raw_word(code: &str, name: &str) -> bool {
    code.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .any(|w| w == name)
}

/// Whether `s` may move the cursor: an assignment to it, a `&mut stack_obj` destination, an
/// object loop (which leaves the cursor where its exits put it), a builtin that moves it
/// without naming it (`find_best_object(..)`, `CreateObject..spawn_into_stack()`, a
/// `SetToNext` step: [`crate::v2::lower::node_moves_cursor_implicitly`]), a call of one of
/// `moving_fns` (inline helpers that do), or a raw block that may write it. A call of a tree
/// never does: the callee's frame has a stack object of its own.
pub(crate) fn moves_cursor(s: &V2Stmt, moving_fns: &BTreeSet<String>) -> bool {
    let list = std::slice::from_ref(s);
    let mut found = false;
    walk_stmts(list, &mut |st| match st {
        V2Stmt::RawAir { code, .. } => found |= crate::v2::lower::raw_moves_cursor(code),
        V2Stmt::Assign { target, .. } if is_cursor(target) => found = true,
        V2Stmt::ForEach { iter, .. }
            if !matches!(
                iter,
                crate::v2::ast::ForEachIter::Range { .. } | crate::v2::ast::ForEachIter::Anim(_)
            ) =>
        {
            found = true;
        }
        _ => {
            for e in stmt_exprs(st) {
                walk_expr(e, &mut |x| {
                    found |= matches!(x, V2Expr::MutRef { inner, .. } if is_cursor(inner))
                        || crate::v2::lower::node_moves_cursor_implicitly(x)
                        || calls_one_of(x, moving_fns);
                });
            }
        }
    });
    found
}

/// Whether `e` calls one of `fns` (`f(..)` or `self.f(..)`).
fn calls_one_of(e: &V2Expr, fns: &BTreeSet<String>) -> bool {
    match e {
        V2Expr::Call { callee, .. } => {
            matches!(callee.as_ref(), V2Expr::Ident(_, n) if fns.contains(n))
        }
        V2Expr::MethodCall {
            receiver, method, ..
        } => {
            matches!(receiver.as_ref(), V2Expr::Ident(_, r) if r == "self")
                && fns.contains(method)
        }
        _ => false,
    }
}

/// Whether `list` (nested statements and closures included) binds `name` again.
fn rebinds(list: &[V2Stmt], name: &str) -> Option<Span> {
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
fn writes(list: &[V2Stmt], name: &str) -> Option<Span> {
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

/// `let name: Object = init;` (no `#[slot]`): a handle.
fn handle_let(s: &V2Stmt) -> Option<(Span, &str, &V2Expr)> {
    match s {
        V2Stmt::Let {
            span,
            name,
            tuple: None,
            ty: Some(V2Type::Object),
            init,
            slot: None,
        } => Some((*span, name.as_str(), init)),
        _ => None,
    }
}

/// Rewrites the handles bound in `list` and in every list nested in it.
///
/// Nested lists go first, then this list's handles last to first: a handle's rest of block
/// then holds only the cursor spellings of the handles bound after it, whose cursor moves it
/// sees as moves (and a later handle of the same name has already taken its own uses).
fn desugar_block(
    list: &mut Vec<V2Stmt>,
    fresh: &mut usize,
    moving_fns: &BTreeSet<String>,
) -> Result<()> {
    for s in list.iter_mut() {
        for b in blocks_mut(s) {
            desugar_block(b, fresh, moving_fns)?;
        }
    }
    let mut i = list.len();
    while i > 0 {
        i -= 1;
        let Some((span, name, init)) = handle_let(&list[i]) else {
            continue;
        };
        let name = name.to_owned();
        let init = init.clone();
        if name == CURSOR || name == "self" || name == "_" {
            return Err(Error::at(
                span,
                format!("a cursor handle cannot be named '{name}'"),
            ));
        }
        let rest = &list[i + 1..];
        if let Some(at) = rebinds(rest, &name) {
            return Err(Error::at(
                at,
                format!(
                    "'{name}' names the object the cursor holds for the rest of its block, so it cannot be bound again there"
                ),
            ));
        }
        if let Some(at) = writes(rest, &name) {
            return Err(Error::at(
                at,
                format!(
                    "cursor handle '{name}' is immutable: bind another handle ('let o: Object = ..;') to move the cursor"
                ),
            ));
        }
        if let Some(at) = raw_names(rest, &name) {
            return Err(Error::at(
                at,
                format!(
                    "raw code cannot name cursor handle '{name}': it reads the cursor as 'stack_obj'"
                ),
            ));
        }
        // Where the cursor moves away from the handle's object and where it must be back: a
        // save before the first move after a use, a restore before the next use. The last use
        // itself may move the cursor after reading the handle, as `stack_obj = <expr>;`.
        let mut spills: Vec<(usize, usize)> = Vec::new();
        let last = rest.iter().rposition(|s| mentions(s, &name));
        if let Some(last) = last {
            let mut saved_at: Option<usize> = None;
            for (k, s) in rest[..=last].iter().enumerate() {
                if mentions(s, &name) {
                    if let Some(from) = saved_at.take() {
                        spills.push((from, k));
                    }
                    let reads_then_moves = k == last
                        && matches!(s, V2Stmt::Assign { target, op: V2AssignOp::Set, value, .. }
                            if is_cursor(target) && !moves_cursor_expr(value, moving_fns));
                    if moves_cursor(s, moving_fns) && !reads_then_moves {
                        return Err(Error::at(
                            stmt_span(s),
                            format!(
                                "this statement moves the cursor while it uses '{name}', which names the object the cursor holds"
                            ),
                        ));
                    }
                } else if saved_at.is_none() && moves_cursor(s, moving_fns) {
                    saved_at = Some(k);
                }
            }
            let to = V2Expr::Ident(span, CURSOR.to_owned());
            crate::v2::specialize::subst_stmts(
                &mut list[i + 1..=i + 1 + last],
                &[(name.clone(), to)],
            )?;
        }
        // Each save and restore, last first so the indices hold.
        for &(from, to) in spills.iter().rev() {
            let saved = format!("__cursor_{name}_{}", *fresh);
            *fresh += 1;
            let at_restore = i + 1 + to;
            let rspan = stmt_span(&list[at_restore]);
            list.insert(
                at_restore,
                V2Stmt::Assign {
                    span: rspan,
                    target: V2Expr::Ident(rspan, CURSOR.to_owned()),
                    op: V2AssignOp::Set,
                    value: V2Expr::Ident(rspan, saved.clone()),
                    pad4: None,
                },
            );
            let at_save = i + 1 + from;
            let sspan = stmt_span(&list[at_save]);
            list.insert(
                at_save,
                V2Stmt::Let {
                    span: sspan,
                    name: saved,
                    tuple: None,
                    ty: None,
                    init: V2Expr::Ident(sspan, CURSOR.to_owned()),
                    slot: None,
                },
            );
        }
        if is_cursor(&init) {
            // The handle names the cursor as it is: nothing moves.
            list.remove(i);
        } else {
            list[i] = V2Stmt::Assign {
                span,
                target: V2Expr::Ident(span, CURSOR.to_owned()),
                op: V2AssignOp::Set,
                value: init,
                pad4: None,
            };
        }
    }
    Ok(())
}

/// A raw block in `list` (nested statements included) naming `name`.
fn raw_names(list: &[V2Stmt], name: &str) -> Option<Span> {
    let mut at = None;
    walk_stmts(list, &mut |s| {
        if let V2Stmt::RawAir { code, span } = s
            && raw_word(code, name)
        {
            at = at.or(Some(*span));
        }
    });
    at
}

/// Whether evaluating `e` may move the cursor (as [`moves_cursor`] counts).
pub(crate) fn moves_cursor_expr(e: &V2Expr, moving_fns: &BTreeSet<String>) -> bool {
    let mut found = false;
    walk_expr(e, &mut |x| {
        found |= matches!(x, V2Expr::MutRef { inner, .. } if is_cursor(inner))
            || crate::v2::lower::node_moves_cursor_implicitly(x)
            || calls_one_of(x, moving_fns);
    });
    found
}

fn stmt_span(s: &V2Stmt) -> Span {
    crate::v2::specialize::stmt_span(s)
}

/// The expressions a statement holds directly, mutably.
fn stmt_exprs_mut(s: &mut V2Stmt) -> Vec<&mut V2Expr> {
    match s {
        V2Stmt::Let { init, .. }
        | V2Stmt::LetSome { init, .. }
        | V2Stmt::IfLetSome { init, .. } => vec![init],
        V2Stmt::Assign { target, value, .. } => vec![target, value],
        V2Stmt::WithLock { lock_expr, .. } => vec![lock_expr],
        V2Stmt::While { cond, .. } | V2Stmt::If { cond, .. } => vec![cond],
        V2Stmt::ForEach { iter, .. } => iter.exprs_mut(),
        V2Stmt::Match { scrutinee, .. } => vec![scrutinee],
        V2Stmt::Return { value: Some(v), .. } => vec![v],
        V2Stmt::Expr { expr, .. } => vec![expr],
        _ => Vec::new(),
    }
}

/// Removes each call's `#[stack_obj]` argument in `list`, which must be the cursor.
fn strip_block(list: &mut [V2Stmt], params: &CursorParams) -> Result<()> {
    for s in list.iter_mut() {
        for e in stmt_exprs_mut(s) {
            strip_expr(e, params)?;
        }
        for b in blocks_mut(s) {
            strip_block(b, params)?;
        }
    }
    Ok(())
}

fn strip_expr(e: &mut V2Expr, params: &CursorParams) -> Result<()> {
    let at = match &*e {
        V2Expr::Call { callee, args, .. } => match callee.as_ref() {
            V2Expr::Ident(_, n) => params.trees.get(n).map(|&p| (p, args.len())),
            V2Expr::Path(_, segs) if segs.len() == 2 => params
                .externs
                .get(&(segs[0].clone(), segs[1].clone()))
                .map(|&p| (p, args.len())),
            _ => None,
        },
        V2Expr::MethodCall {
            receiver,
            method,
            args,
            ..
        } if matches!(receiver.as_ref(), V2Expr::Ident(_, r) if r == "self") => {
            params.trees.get(method).map(|&p| (p, args.len()))
        }
        _ => None,
    };
    let args: &mut Vec<CallArg> = match e {
        V2Expr::Call { args, .. } | V2Expr::MethodCall { args, .. } => args,
        V2Expr::Block { body, .. } | V2Expr::Closure { body, .. } => {
            return strip_block(body, params);
        }
        other => {
            for c in children_mut(other) {
                strip_expr(c, params)?;
            }
            return Ok(());
        }
    };
    for a in args.iter_mut() {
        strip_expr(&mut a.value, params)?;
    }
    if let Some(((index, count), given)) = at
        && given >= count
    {
        let k = given - count + index;
        let arg = &args[k];
        if !is_cursor(&arg.value) {
            return Err(Error::at(
                arg.span,
                "a '#[stack_obj]' argument is the object the cursor holds: pass a handle ('let o: Object = ..;'), a '#[stack_obj]' parameter or 'stack_obj'",
            ));
        }
        args.remove(k);
    }
    if let V2Expr::Call { callee, .. }
    | V2Expr::MethodCall {
        receiver: callee, ..
    } = e
    {
        strip_expr(callee, params)?;
    }
    Ok(())
}

/// The direct subexpressions of `e` other than a call's arguments, mutably.
fn children_mut(e: &mut V2Expr) -> Vec<&mut V2Expr> {
    match e {
        V2Expr::Tuple(_, items) | V2Expr::Array(_, items) => items.iter_mut().collect(),
        V2Expr::Field { base, .. } => vec![base],
        V2Expr::Index { base, index, .. } => vec![base, index],
        V2Expr::Deref { inner, .. }
        | V2Expr::Unsafe { inner, .. }
        | V2Expr::MutRef { inner, .. }
        | V2Expr::Unary { inner, .. }
        | V2Expr::Try { inner, .. } => vec![inner],
        V2Expr::Binary { lhs, rhs, .. } => vec![lhs, rhs],
        V2Expr::Match {
            scrutinee, arms, ..
        } => std::iter::once(scrutinee.as_mut())
            .chain(arms.iter_mut().map(|a| &mut a.value))
            .collect(),
        V2Expr::If {
            cond,
            then_value,
            else_value,
            ..
        } => vec![cond, then_value, else_value],
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desugared(src: &str) -> String {
        let mut file = crate::v2::parser::parse_v2_file(src).expect("parses");
        desugar_file(&mut file).expect("desugars");
        format!("{file:?}")
    }

    #[test]
    fn handle_reads_as_the_cursor() {
        let a = desugared(
            "object \"T\" { #[bhav(id = 4096)] fn f(&mut self) { let o: Object = self.id; o.attr[1] = 2; } }",
        );
        let b = desugared(
            "object \"T\" { #[bhav(id = 4096)] fn f(&mut self) { stack_obj = self.id; stack_obj.attr[1] = 2; } }",
        );
        // Spans differ; the shapes agree.
        assert_eq!(
            a.matches("stack_obj").count(),
            b.matches("stack_obj").count()
        );
        assert!(!a.contains("\"o\""));
    }
}
