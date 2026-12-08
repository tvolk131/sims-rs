//! Block-scoped compile-time constants and inline operand splits.
//!
//! `const NAME[: T] = v;` inside a block names a compile-time operand (a literal, another
//! constant, an enum path or a tuning field) for the statements after it, as Rust's `const`
//! items inside a function do. The parser substitutes the value where the name is used when it
//! closes the block (`expand_block`), so later passes never see the name. Since v2.36 a
//! block `const` takes no run-time `if` / `match` selector: a value chosen at run time is a
//! `let` (or the branches written out), as in Rust.
//!
//! A `match` / `if` expression whose arms are compile-time operands, used directly as a
//! builtin's operand, is split by the lowering into one statement per arm
//! (`split_inline_operand`), so an operand that must be a compile-time constant (a GUID, a
//! string index, an animation) can still vary by branch.
//!
//! Soundness rules for a block `const`, checked here:
//! - its value is a compile-time operand, and never `stack_obj` (which primitives change) or a
//!   variable (the parser refuses those);
//! - the statements that use it may not redeclare it, assign or borrow it, or name it inside
//!   `raw { }` (which substitution cannot reach), and may not declare a name its value reads.

use crate::error::{Error, Result, Span};
use crate::v2::ast::{CallArg, GuardInit, MatchArm, MatchPattern, V2Expr, V2Stmt, V2UnaryOp};

/// A parsed block `const`, expanded against the statements after it by [`expand_block`].
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ConstBinding {
    pub span: Span,
    /// The bound name and its span.
    pub name: (Span, String),
    /// The compile-time operand it names.
    pub value: V2Expr,
}

/// A statement of a block as the parser collects it, before bindings are expanded.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum BlockItem {
    Stmt(V2Stmt),
    Bind(ConstBinding),
}

/// Expands every binding in `items` (last first, so an earlier binding's region holds the later
/// ones already expanded).
pub(crate) fn expand_block(items: Vec<BlockItem>) -> Result<Vec<V2Stmt>> {
    let mut out: Vec<V2Stmt> = Vec::new();
    for item in items.into_iter().rev() {
        match item {
            BlockItem::Stmt(s) => out.push(s),
            BlockItem::Bind(b) => {
                out.reverse();
                let expanded = expand(b, out)?;
                out = expanded;
                out.reverse();
            }
        }
    }
    out.reverse();
    Ok(out)
}

/// `binding` followed by `rest`: `rest` with the value substituted for the name in the
/// statements that use it.
fn expand(binding: ConstBinding, mut rest: Vec<V2Stmt>) -> Result<Vec<V2Stmt>> {
    let name = binding.name.1.clone();
    check_value(&binding)?;
    let end = region_end(&rest, std::slice::from_ref(&name));
    let tail = rest.split_off(end);
    let mut region = rest;
    check_region(&region, &binding, &name)?;
    subst_stmts(&mut region, &[(name, binding.value)])?;
    region.extend(tail);
    Ok(region)
}

/// A block `const`'s value is a compile-time operand, and not `stack_obj`.
fn check_value(binding: &ConstBinding) -> Result<()> {
    let v = &binding.value;
    if matches!(v, V2Expr::Ident(_, n) if n == "stack_obj") {
        return Err(Error::at(
            v.span(),
            "a 'const' cannot name 'stack_obj', which primitives change; copy it into a local first",
        ));
    }
    if !is_const_operand(v) {
        return Err(Error::at(
            v.span(),
            "a 'const' inside a block takes a compile-time operand: a literal, another 'const', an enum path, or a tuning field ('Tuning.name')",
        ));
    }
    Ok(())
}

/// A value that means the same thing wherever it is substituted: a literal, a name (checked
/// against writes in the region), an enum path, or a field of a capitalized name (a tuning
/// table, `Tuning.name`).
fn is_const_operand(e: &V2Expr) -> bool {
    match e.without_unsafe() {
        V2Expr::Int(..) | V2Expr::Bool(..) | V2Expr::Str(..) | V2Expr::Ident(..) => true,
        V2Expr::Path(..) => true,
        V2Expr::Unary {
            op: V2UnaryOp::Neg,
            inner,
            ..
        } => matches!(inner.without_unsafe(), V2Expr::Int(..)),
        V2Expr::Field { base, .. } => {
            matches!(base.without_unsafe(), V2Expr::Ident(_, n) if n.starts_with(|c: char| c.is_ascii_uppercase()))
        }
        _ => false,
    }
}

/// The name a block `const`'s value reads (a bare name, or the table of `Table.entry`), with
/// its span.
pub(crate) fn yielded_idents_at(binding: &ConstBinding) -> Vec<(Span, String)> {
    let root = match binding.value.without_unsafe() {
        V2Expr::Field { base, .. } => base.without_unsafe(),
        other => other,
    };
    match root {
        V2Expr::Ident(span, n) => vec![(*span, n.clone())],
        _ => Vec::new(),
    }
}

/// One past the last statement of the region: the last statement naming a bound name, extended
/// until no statement after it names a `let` the region declares.
fn region_end(rest: &[V2Stmt], names: &[String]) -> usize {
    let mut watched: Vec<String> = names.to_vec();
    let mut end = 0;
    loop {
        let last = rest
            .iter()
            .rposition(|s| watched.iter().any(|n| stmt_mentions(s, n)))
            .map_or(0, |i| i + 1);
        let new_end = last.max(end);
        let mut declared = Vec::new();
        for s in &rest[..new_end] {
            if matches!(
                s,
                V2Stmt::Let { .. } | V2Stmt::LetSome { .. } | V2Stmt::LetUninit { .. }
            ) {
                declared.extend(s.binding_names().cloned());
            }
        }
        let grew = new_end != end || declared.iter().any(|d| !watched.contains(d));
        end = new_end;
        for d in declared {
            if !watched.contains(&d) {
                watched.push(d);
            }
        }
        if !grew {
            return end;
        }
    }
}

fn check_region(region: &[V2Stmt], binding: &ConstBinding, n: &str) -> Result<()> {
    if let Some(span) = find_binding_of(region, n) {
        return Err(Error::at(
            span,
            format!("'{n}' is a 'const'; it cannot be redeclared in the statements that use it"),
        ));
    }
    if let Some(span) = find_write_through(region, n) {
        return Err(Error::at(
            span,
            format!("'{n}' is a 'const', so it cannot be assigned or borrowed"),
        ));
    }
    if let Some(span) = find_raw_mention(region, n) {
        return Err(Error::at(
            span,
            format!("'{n}' is a block 'const', which 'raw {{ }}' cannot name"),
        ));
    }
    // A name the value reads is never a variable (the parser refuses that), so nothing can
    // write it, but a declaration in the region would capture the substituted name.
    for (_, y) in yielded_idents_at(binding) {
        if let Some(span) = find_binding_of(region, &y) {
            return Err(Error::at(
                span,
                format!(
                    "a 'const' names '{y}', so the statements that use it cannot declare '{y}'"
                ),
            ));
        }
    }
    Ok(())
}

pub fn stmt_span(s: &V2Stmt) -> Span {
    match s {
        V2Stmt::Let { span, .. }
        | V2Stmt::LetSome { span, .. }
        | V2Stmt::IfLetSome { span, .. }
        | V2Stmt::Assign { span, .. }
        | V2Stmt::WithLock { span, .. }
        | V2Stmt::Guard { span, .. }
        | V2Stmt::Release { span, .. }
        | V2Stmt::Defer { span, .. }
        | V2Stmt::While { span, .. }
        | V2Stmt::ForEach { span, .. }
        | V2Stmt::If { span, .. }
        | V2Stmt::Match { span, .. }
        | V2Stmt::Block { span, .. }
        | V2Stmt::Break { span, .. }
        | V2Stmt::Continue { span, .. }
        | V2Stmt::Return { span, .. }
        | V2Stmt::ReturnError { span, .. }
        | V2Stmt::Expr { span, .. }
        | V2Stmt::RawAir { span, .. }
        | V2Stmt::LetUninit { span, .. } => *span,
    }
}

// ---------------------------------------------------------------------------------------------
// Walkers
// ---------------------------------------------------------------------------------------------

/// The expressions a statement evaluates itself (not those of nested statements).
pub fn stmt_exprs(s: &V2Stmt) -> Vec<&V2Expr> {
    match s {
        V2Stmt::Let { init, .. }
        | V2Stmt::LetSome { init, .. }
        | V2Stmt::IfLetSome { init, .. } => vec![init],
        V2Stmt::Assign { target, value, .. } => vec![target, value],
        V2Stmt::WithLock { lock_expr, .. } => vec![lock_expr],
        V2Stmt::Guard { init, .. } => init.exprs(),
        V2Stmt::While { cond, .. } | V2Stmt::If { cond, .. } => vec![cond],
        V2Stmt::ForEach { iter, .. } => iter.exprs(),
        V2Stmt::Match { scrutinee, .. } => vec![scrutinee],
        V2Stmt::Return { value, .. } => value.iter().collect(),
        V2Stmt::Expr { expr, .. } => vec![expr],
        V2Stmt::Release { .. }
        | V2Stmt::Defer { .. }
        | V2Stmt::Block { .. }
        | V2Stmt::Break { .. }
        | V2Stmt::Continue { .. }
        | V2Stmt::ReturnError { .. }
        | V2Stmt::RawAir { .. }
        | V2Stmt::LetUninit { .. } => vec![],
    }
}

/// The bodies of any `|param| { ... }` closures nested in `expr` (an iterator combinator's test).
pub fn closure_bodies(expr: &V2Expr) -> Vec<&[V2Stmt]> {
    fn walk<'e>(e: &'e V2Expr, out: &mut Vec<&'e [V2Stmt]>) {
        match e {
            V2Expr::Closure { body, .. } => out.push(body),
            V2Expr::MethodCall { receiver, args, .. } => {
                walk(receiver, out);
                for a in args {
                    walk(&a.value, out);
                }
            }
            V2Expr::Call { callee, args, .. } => {
                walk(callee, out);
                for a in args {
                    walk(&a.value, out);
                }
            }
            V2Expr::Try { inner, .. }
            | V2Expr::Unary { inner, .. }
            | V2Expr::Unsafe { inner, .. }
            | V2Expr::Deref { inner, .. }
            | V2Expr::MutRef { inner, .. } => walk(inner, out),
            V2Expr::Binary { lhs, rhs, .. } => {
                walk(lhs, out);
                walk(rhs, out);
            }
            V2Expr::Field { base, .. } => walk(base, out),
            V2Expr::Index { base, index, .. } => {
                walk(base, out);
                walk(index, out);
            }
            V2Expr::Tuple(_, items) | V2Expr::Array(_, items) => {
                for i in items {
                    walk(i, out);
                }
            }
            V2Expr::If {
                cond,
                then_value,
                else_value,
                ..
            } => {
                walk(cond, out);
                walk(then_value, out);
                walk(else_value, out);
            }
            V2Expr::Match {
                scrutinee, arms, ..
            } => {
                walk(scrutinee, out);
                for a in arms {
                    walk(&a.value, out);
                }
            }
            V2Expr::Block { .. }
            | V2Expr::Int(..)
            | V2Expr::Bool(..)
            | V2Expr::Str(..)
            | V2Expr::Ident(..)
            | V2Expr::Path(..) => {}
        }
    }
    let mut out = Vec::new();
    walk(expr, &mut out);
    out
}

/// The statement lists nested in a statement.
pub fn stmt_bodies(s: &V2Stmt) -> Vec<&[V2Stmt]> {
    match s {
        V2Stmt::LetSome { else_body, .. } => vec![else_body],
        V2Stmt::ForEach {
            body, else_body, ..
        } => std::iter::once(body.as_slice())
            .chain(else_body.as_deref())
            .collect(),
        V2Stmt::WithLock { body, .. }
        | V2Stmt::Defer { body, .. }
        | V2Stmt::Block { body, .. }
        | V2Stmt::While { body, .. } => vec![body],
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
        V2Stmt::Match { arms, .. } => arms.iter().map(|a| a.body.as_slice()).collect(),
        V2Stmt::Guard { init, body, .. } => {
            let mut out = init.bodies();
            out.push(body);
            out
        }
        V2Stmt::Let { init, .. } => {
            let mut out = init_blocks(init);
            out.extend(closure_bodies(init));
            out
        }
        V2Stmt::Expr { expr, .. } => closure_bodies(expr),
        _ => vec![],
    }
}

/// The bodies of the diverging `{ ..; return ..; }` branches of a `let` initializer
/// (`let x = if c { v } else { return false; };`). The parser allows such a branch only as an
/// arm of the initializer's `if` / `match` chain, so this follows only that chain.
pub(super) fn init_blocks(init: &V2Expr) -> Vec<&[V2Stmt]> {
    fn walk<'e>(e: &'e V2Expr, out: &mut Vec<&'e [V2Stmt]>) {
        match e {
            V2Expr::Unsafe { inner, .. } => walk(inner, out),
            V2Expr::Block { body, .. } => out.push(body),
            V2Expr::If {
                then_value,
                else_value,
                ..
            } => {
                walk(then_value, out);
                walk(else_value, out);
            }
            V2Expr::Match { arms, .. } => arms.iter().for_each(|a| walk(&a.value, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    walk(init, &mut out);
    out
}

/// Whether `pred` holds for any statement of `stmts`, nested bodies included.
pub fn stmts_any(stmts: &[V2Stmt], pred: &dyn Fn(&V2Stmt) -> bool) -> bool {
    stmts
        .iter()
        .any(|s| pred(s) || stmt_bodies(s).into_iter().any(|b| stmts_any(b, pred)))
}

fn stmt_mentions(s: &V2Stmt, name: &str) -> bool {
    if let V2Stmt::RawAir { code, .. } = s {
        return raw_names(code, name);
    }
    if let V2Stmt::Match { arms, .. } = s
        && arms.iter().any(|a| pattern_names(&a.pattern, name))
    {
        return true;
    }
    stmt_exprs(s).into_iter().any(|e| expr_mentions(e, name))
        || stmt_bodies(s)
            .into_iter()
            .any(|b| b.iter().any(|s| stmt_mentions(s, name)))
}

fn pattern_names(p: &MatchPattern, name: &str) -> bool {
    match p {
        MatchPattern::Ident(_, n) => n == name,
        MatchPattern::Or(_, alts) => alts.iter().any(|a| pattern_names(a, name)),
        _ => false,
    }
}

/// Whether `e` reads `name` (a callee name is not a read).
fn expr_mentions(e: &V2Expr, name: &str) -> bool {
    let mut found = false;
    visit_expr(e, &mut |x| {
        if let V2Expr::Ident(_, n) = x
            && n == name
        {
            found = true;
        }
        if let V2Expr::Match { arms, .. } = x
            && arms.iter().any(|a| pattern_names(&a.pattern, name))
        {
            found = true;
        }
    });
    found
}

/// Calls `f` on `e` and every expression inside it, except a call's callee name. The
/// statements of a diverging branch (`V2Expr::Block`) are not visited: they are a nested body
/// (see [`stmt_bodies`]).
pub fn visit_expr(e: &V2Expr, f: &mut dyn FnMut(&V2Expr)) {
    f(e);
    match e {
        V2Expr::Block { .. }
        | V2Expr::Closure { .. }
        | V2Expr::Int(..)
        | V2Expr::Bool(..)
        | V2Expr::Str(..)
        | V2Expr::Ident(..)
        | V2Expr::Path(..) => {}
        V2Expr::Tuple(_, items) | V2Expr::Array(_, items) => {
            items.iter().for_each(|i| visit_expr(i, f))
        }
        V2Expr::Field { base, .. } => visit_expr(base, f),
        V2Expr::Index { base, index, .. } => {
            visit_expr(base, f);
            visit_expr(index, f);
        }
        V2Expr::Deref { inner, .. }
        | V2Expr::MutRef { inner, .. }
        | V2Expr::Unary { inner, .. }
        | V2Expr::Unsafe { inner, .. }
        | V2Expr::Try { inner, .. } => visit_expr(inner, f),
        V2Expr::Binary { lhs, rhs, .. } => {
            visit_expr(lhs, f);
            visit_expr(rhs, f);
        }
        V2Expr::Call { callee, args, .. } => {
            if !matches!(callee.as_ref(), V2Expr::Ident(..)) {
                visit_expr(callee, f);
            }
            args.iter().for_each(|a| visit_expr(&a.value, f));
        }
        V2Expr::MethodCall { receiver, args, .. } => {
            visit_expr(receiver, f);
            args.iter().for_each(|a| visit_expr(&a.value, f));
        }
        V2Expr::Match {
            scrutinee, arms, ..
        } => {
            visit_expr(scrutinee, f);
            arms.iter().for_each(|a| visit_expr(&a.value, f));
        }
        V2Expr::If {
            cond,
            then_value,
            else_value,
            ..
        } => {
            visit_expr(cond, f);
            visit_expr(then_value, f);
            visit_expr(else_value, f);
        }
    }
}

/// Whether `raw { }` code names the identifier `name`, read from its `.air` tokens (so strings
/// and comments do not count). Code that does not lex is assumed to.
fn raw_names(code: &crate::v2::ast::RawCode, name: &str) -> bool {
    code.tokens().map_or(true, |tokens| {
        tokens
            .iter()
            .any(|t| matches!(&t.kind, crate::lexer::TokenKind::Ident(n) if n == name))
    })
}

fn find_raw_mention(stmts: &[V2Stmt], name: &str) -> Option<Span> {
    for s in stmts {
        if let V2Stmt::RawAir { span, code } = s
            && raw_names(code, name)
        {
            return Some(*span);
        }
        for b in stmt_bodies(s) {
            if let Some(span) = find_raw_mention(b, name) {
                return Some(span);
            }
        }
    }
    None
}

/// A declaration of `name` anywhere in `stmts` (a `let`, a loop binding, an animation event).
fn find_binding_of(stmts: &[V2Stmt], name: &str) -> Option<Span> {
    for s in stmts {
        let mut binds = s.binds(name);
        if !binds {
            for e in stmt_exprs(s) {
                visit_expr(e, &mut |x| {
                    if let V2Expr::Closure { param, .. } = x
                        && param == name
                    {
                        binds = true;
                    }
                });
            }
        }
        if binds {
            return Some(stmt_span(s));
        }
        for b in stmt_bodies(s) {
            if let Some(span) = find_binding_of(b, name) {
                return Some(span);
            }
        }
    }
    None
}

/// The root variable an assignment target or `&mut` names (`x`, `x.f`, `x[i]`, `*x`).
fn root_ident(e: &V2Expr) -> Option<&str> {
    match e {
        V2Expr::Ident(_, n) => Some(n),
        V2Expr::Field { base, .. } | V2Expr::Index { base, .. } => root_ident(base),
        V2Expr::Deref { inner, .. } | V2Expr::Unsafe { inner, .. } => root_ident(inner),
        _ => None,
    }
}

/// A statement that may change `name`: a declaration of it, an assignment to it, `&mut name`,
/// or `name` passed bare to any call (builtins write out-operands this way).
fn find_write(stmts: &[V2Stmt], name: &str) -> Option<Span> {
    if let Some(span) = find_binding_of(stmts, name) {
        return Some(span);
    }
    for s in stmts {
        let assigns =
            matches!(s, V2Stmt::Assign { target, .. } if root_ident(target) == Some(name));
        let mut passes = false;
        for e in stmt_exprs(s) {
            visit_expr(e, &mut |x| match x {
                V2Expr::MutRef { inner, .. } if root_ident(inner) == Some(name) => passes = true,
                V2Expr::Call { args, .. } | V2Expr::MethodCall { args, .. }
                    if args_bare(args, name) =>
                {
                    passes = true;
                }
                _ => {}
            });
        }
        if assigns || passes {
            return Some(stmt_span(s));
        }
        for b in stmt_bodies(s) {
            if let Some(span) = find_write(b, name) {
                return Some(span);
            }
        }
    }
    None
}

/// A statement that assigns the bound name `name` itself (`X = v`, `X += v`) or borrows it
/// (`&mut X`): substitution would turn it into a write of the yielded operand.
fn find_write_through(stmts: &[V2Stmt], name: &str) -> Option<Span> {
    for s in stmts {
        let assigns = matches!(s, V2Stmt::Assign { target: V2Expr::Ident(_, n), .. } if n == name);
        let mut borrows = false;
        for e in stmt_exprs(s) {
            visit_expr(e, &mut |x| {
                if matches!(x, V2Expr::MutRef { inner, .. } if matches!(inner.as_ref(), V2Expr::Ident(_, n) if n == name))
                {
                    borrows = true;
                }
            });
        }
        if assigns || borrows {
            return Some(stmt_span(s));
        }
        for b in stmt_bodies(s) {
            if let Some(span) = find_write_through(b, name) {
                return Some(span);
            }
        }
    }
    None
}

fn args_bare(args: &[CallArg], name: &str) -> bool {
    args.iter()
        .any(|a| matches!(&a.value, V2Expr::Ident(_, n) if n == name))
}

// ---------------------------------------------------------------------------------------------
// Substitution
// ---------------------------------------------------------------------------------------------

pub(super) fn subst_stmts(stmts: &mut [V2Stmt], pairs: &[(String, V2Expr)]) -> Result<()> {
    for s in stmts {
        subst_stmt(s, pairs)?;
    }
    Ok(())
}

/// [`subst_stmt`] on a guard. Out of line, to keep the guard's temporaries out of the
/// recursive frame.
#[inline(never)]
fn subst_guard(
    init: &mut GuardInit,
    body: &mut [V2Stmt],
    pairs: &[(String, V2Expr)],
) -> Result<()> {
    for e in init.exprs_mut() {
        subst_expr(e, pairs)?;
    }
    for b in init.bodies_mut() {
        subst_stmts(b, pairs)?;
    }
    subst_stmts(body, pairs)
}

fn subst_stmt(s: &mut V2Stmt, pairs: &[(String, V2Expr)]) -> Result<()> {
    match s {
        V2Stmt::Let { init, .. } => subst_expr(init, pairs)?,
        V2Stmt::LetSome {
            init, else_body, ..
        } => {
            subst_expr(init, pairs)?;
            subst_stmts(else_body, pairs)?;
        }
        V2Stmt::Assign { target, value, .. } => {
            subst_expr(target, pairs)?;
            subst_expr(value, pairs)?;
        }
        V2Stmt::WithLock {
            lock_expr, body, ..
        } => {
            subst_expr(lock_expr, pairs)?;
            subst_stmts(body, pairs)?;
        }
        V2Stmt::Defer { body, .. } | V2Stmt::Block { body, .. } => subst_stmts(body, pairs)?,
        V2Stmt::Guard { init, body, .. } => subst_guard(init, body, pairs)?,
        V2Stmt::While { cond, body, .. } => {
            subst_expr(cond, pairs)?;
            subst_stmts(body, pairs)?;
        }
        V2Stmt::ForEach {
            iter,
            body,
            else_body,
            ..
        } => {
            for e in iter.exprs_mut() {
                subst_expr(e, pairs)?;
            }
            subst_stmts(body, pairs)?;
            if let Some(else_body) = else_body {
                subst_stmts(else_body, pairs)?;
            }
        }
        V2Stmt::If {
            cond: init,
            then_body,
            else_body,
            ..
        }
        | V2Stmt::IfLetSome {
            init,
            then_body,
            else_body,
            ..
        } => {
            subst_expr(init, pairs)?;
            subst_stmts(then_body, pairs)?;
            subst_stmts(else_body, pairs)?;
        }
        V2Stmt::Match {
            scrutinee, arms, ..
        } => {
            subst_expr(scrutinee, pairs)?;
            for arm in arms {
                subst_pattern(&mut arm.pattern, pairs)?;
                subst_stmts(&mut arm.body, pairs)?;
            }
        }
        V2Stmt::Return { value, .. } => {
            if let Some(v) = value {
                subst_expr(v, pairs)?;
            }
        }
        V2Stmt::Expr { expr, .. } => subst_expr(expr, pairs)?,
        V2Stmt::Break { .. }
        | V2Stmt::Continue { .. }
        | V2Stmt::ReturnError { .. }
        | V2Stmt::RawAir { .. }
        | V2Stmt::Release { .. }
        | V2Stmt::LetUninit { .. } => {}
    }
    Ok(())
}

/// A pattern naming a bound name takes its value: a number, a name, or a path.
fn subst_pattern(p: &mut MatchPattern, pairs: &[(String, V2Expr)]) -> Result<()> {
    match p {
        MatchPattern::Ident(span, n) => {
            let Some((_, v)) = pairs.iter().find(|(k, _)| k == n) else {
                return Ok(());
            };
            *p = match v.without_unsafe() {
                V2Expr::Int(_, i) => MatchPattern::Int(*span, pattern_int(*span, *i)?),
                V2Expr::Unary {
                    op: V2UnaryOp::Neg,
                    inner,
                    ..
                } => match inner.as_ref() {
                    V2Expr::Int(_, i) => MatchPattern::Int(*span, pattern_int(*span, -*i)?),
                    _ => return Err(not_a_pattern(*span, n)),
                },
                V2Expr::Ident(_, m) => MatchPattern::Ident(*span, m.clone()),
                V2Expr::Path(_, segs) => MatchPattern::Path(*span, segs.clone()),
                _ => return Err(not_a_pattern(*span, n)),
            };
        }
        MatchPattern::Or(_, alts) => {
            for a in alts {
                subst_pattern(a, pairs)?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn pattern_int(span: Span, v: i64) -> Result<i16> {
    i16::try_from(v).map_err(|_| Error::at(span, format!("{v} is out of i16 range for a pattern")))
}

fn not_a_pattern(span: Span, name: &str) -> Error {
    Error::at(
        span,
        format!("'{name}' is bound to a value that cannot be a match pattern here"),
    )
}

/// `e` with each `from` it reads as `to` (an identifier substitution, as specialization does).
pub(super) fn subst_ident(e: &V2Expr, from: &str, to: V2Expr) -> V2Expr {
    let mut out = e.clone();
    let pairs = [(from.to_owned(), to)];
    // An identifier always substitutes: only a match pattern bound to a non-pattern errs.
    let _ = subst_expr(&mut out, &pairs);
    out
}

fn subst_expr(e: &mut V2Expr, pairs: &[(String, V2Expr)]) -> Result<()> {
    if let V2Expr::Ident(_, n) = e
        && let Some((_, v)) = pairs.iter().find(|(k, _)| k == n)
    {
        *e = v.clone();
        return Ok(());
    }
    match e {
        V2Expr::Int(..)
        | V2Expr::Bool(..)
        | V2Expr::Str(..)
        | V2Expr::Ident(..)
        | V2Expr::Path(..) => {}
        V2Expr::Tuple(_, items) | V2Expr::Array(_, items) => {
            for i in items {
                subst_expr(i, pairs)?;
            }
        }
        V2Expr::Field { base, .. } => subst_expr(base, pairs)?,
        V2Expr::Index { base, index, .. } => {
            subst_expr(base, pairs)?;
            subst_expr(index, pairs)?;
        }
        V2Expr::Deref { inner, .. }
        | V2Expr::MutRef { inner, .. }
        | V2Expr::Unary { inner, .. }
        | V2Expr::Unsafe { inner, .. }
        | V2Expr::Try { inner, .. } => subst_expr(inner, pairs)?,
        V2Expr::Binary { lhs, rhs, .. } => {
            subst_expr(lhs, pairs)?;
            subst_expr(rhs, pairs)?;
        }
        V2Expr::Call { callee, args, .. } => {
            if !matches!(callee.as_ref(), V2Expr::Ident(..)) {
                subst_expr(callee, pairs)?;
            }
            for a in args {
                subst_expr(&mut a.value, pairs)?;
            }
        }
        V2Expr::MethodCall { receiver, args, .. } => {
            subst_expr(receiver, pairs)?;
            for a in args {
                subst_expr(&mut a.value, pairs)?;
            }
        }
        V2Expr::Match {
            scrutinee, arms, ..
        } => {
            subst_expr(scrutinee, pairs)?;
            for arm in arms {
                subst_pattern(&mut arm.pattern, pairs)?;
                subst_expr(&mut arm.value, pairs)?;
            }
        }
        V2Expr::If {
            cond,
            then_value,
            else_value,
            ..
        } => {
            subst_expr(cond, pairs)?;
            subst_expr(then_value, pairs)?;
            subst_expr(else_value, pairs)?;
        }
        V2Expr::Block { body, .. } | V2Expr::Closure { body, .. } => subst_stmts(body, pairs)?,
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Inline operands
// ---------------------------------------------------------------------------------------------

/// `f(.., key: match s { P => v, .. }, ..);` → `match s { P => f(.., key: v, ..); .. }` when
/// every arm of the first such operand is a compile-time operand, and neither its tests nor the
/// other operands make calls or borrow (so testing first does not reorder anything observable:
/// a test that wrote a cell would run before an earlier operand reads it). `args` are the statement's
/// call arguments; `rebuild` makes the statement again from rewritten arguments. `None` when no
/// operand qualifies.
pub(crate) fn split_inline_operand(
    span: Span,
    args: &[CallArg],
    rebuild: &dyn Fn(Vec<CallArg>) -> V2Stmt,
) -> Option<V2Stmt> {
    let at = args.iter().position(|a| inline_selector(&a.value))?;
    let others_pure = args.iter().enumerate().all(|(i, a)| {
        i == at
            || match &a.value {
                // An `&mut place` out-parameter only names the builtin's destination cell;
                // it evaluates nothing before the call unless its place itself calls.
                V2Expr::MutRef { inner, .. } => !makes_call(inner),
                other => !makes_call(other),
            }
    });
    if !others_pure || !selector_tests_pure(&args[at].value) {
        return None;
    }
    // A name an arm yields must hold the same value where the statement reads it.
    let stmt = [rebuild(args.to_vec())];
    let mut leaves = Vec::new();
    selector_leaves(&args[at].value, &mut leaves);
    if leaves.iter().any(|v| match v {
        V2Expr::Ident(_, n) => find_write(&stmt, n).is_some(),
        _ => false,
    }) {
        return None;
    }
    let with = |value: &V2Expr| {
        let mut new_args = args.to_vec();
        new_args[at].value = value.clone();
        vec![rebuild(new_args)]
    };
    Some(split_selector(span, &args[at].value, &with))
}

/// One statement per arm of an inline selector, `with` making each arm's statements.
fn split_selector(span: Span, value: &V2Expr, with: &dyn Fn(&V2Expr) -> Vec<V2Stmt>) -> V2Stmt {
    match value {
        V2Expr::Match {
            scrutinee, arms, ..
        } => V2Stmt::Match {
            span,
            scrutinee: scrutinee.as_ref().clone(),
            arms: arms
                .iter()
                .map(|a| MatchArm {
                    span: a.span,
                    pattern: a.pattern.clone(),
                    body: with(&a.value),
                })
                .collect(),
        },
        V2Expr::If { .. } => if_chain(span, value, with),
        _ => unreachable!("inline_selector accepts only match and if"),
    }
}

fn if_chain(span: Span, e: &V2Expr, with: &dyn Fn(&V2Expr) -> Vec<V2Stmt>) -> V2Stmt {
    let V2Expr::If {
        cond,
        then_value,
        else_value,
        ..
    } = e
    else {
        unreachable!("if_chain is called on an 'if' expression");
    };
    let else_body = match else_value.as_ref() {
        nested @ V2Expr::If { .. } => vec![if_chain(span, nested, with)],
        v => with(v),
    };
    V2Stmt::If {
        span,
        cond: cond.as_ref().clone(),
        then_body: with(then_value),
        else_body,
    }
}

/// A `match` ending in `_` or an `if` chain whose every arm is a compile-time operand.
fn inline_selector(e: &V2Expr) -> bool {
    let leaf = |v: &V2Expr| is_const_operand(v);
    match e {
        V2Expr::Match { arms, .. } => {
            matches!(
                arms.last().map(|a| &a.pattern),
                Some(MatchPattern::Wildcard(_))
            ) && arms.iter().all(|a| leaf(&a.value))
        }
        V2Expr::If {
            then_value,
            else_value,
            ..
        } => {
            leaf(then_value)
                && match else_value.as_ref() {
                    nested @ V2Expr::If { .. } => inline_selector(nested),
                    v => leaf(v),
                }
        }
        _ => false,
    }
}

/// The arm values of an inline selector.
fn selector_leaves<'e>(e: &'e V2Expr, out: &mut Vec<&'e V2Expr>) {
    match e {
        V2Expr::Match { arms, .. } => out.extend(arms.iter().map(|a| &a.value)),
        V2Expr::If {
            then_value,
            else_value,
            ..
        } => {
            out.push(then_value);
            match else_value.as_ref() {
                nested @ V2Expr::If { .. } => selector_leaves(nested, out),
                v => out.push(v),
            }
        }
        _ => {}
    }
}

/// Whether the tests of an inline selector (its scrutinee, or each condition of an `if`
/// chain) make no call and borrow nothing.
fn selector_tests_pure(e: &V2Expr) -> bool {
    match e {
        V2Expr::Match { scrutinee, .. } => !makes_call(scrutinee),
        V2Expr::If {
            cond, else_value, ..
        } => !makes_call(cond) && selector_tests_pure(else_value),
        _ => true,
    }
}

/// Whether `e` makes a call or borrows (`&mut`), either of which may write.
fn makes_call(e: &V2Expr) -> bool {
    let mut found = false;
    visit_expr(e, &mut |x| {
        if matches!(
            x,
            V2Expr::Call { .. } | V2Expr::MethodCall { .. } | V2Expr::MutRef { .. }
        ) {
            found = true;
        }
    });
    found
}
