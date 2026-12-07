//! Staged call arguments, `temps(v0, .., vn-1)` (v3.1 Wave 4A).
//!
//! A call whose callee takes its arguments in the temps (`call ID(temps)`: the temps
//! pass-through `f(temps)`, or an argless tree or library call) reads `temp[0]..` as its
//! caller left them. `temps(v0, .., vn-1)` as the last argument of such a call names the words
//! it passes: the statement holding the call (an expression statement, `let`, an assignment's
//! value, an `if`'s whole condition or a `return`'s value, under `!` and `?`) is
//! `temp[0] = v0; .. temp[n-1] = vn-1;` and then the statement with the pass-through `temps`
//! in its place, so the form builds exactly the nodes that spelling builds.
//!
//! The words are written in order, each before the next value is evaluated, so no value reads
//! a temp (it would read the word an earlier value wrote, not the caller's). A call takes one
//! to eight words, and `temps(..)` anywhere else is refused.

use crate::error::{Error, Result};
use crate::v2::analysis::{stmt_exprs, walk_expr};
use crate::v2::ast::{CallArg, V2AssignOp, V2Expr, V2Stmt, V2UnaryOp};

/// The form's name: `temps(v0, .., vn-1)`.
pub const TEMPS: &str = "temps";

/// What `temps(..)` leaves in the call: the pass-through `temps`, under a name no source can
/// spell, so a binding or `const` named `temps` does not take it.
pub(crate) const STAGED: &str = "temps!";

/// The most words a call takes in the temps.
pub const MAX_STAGED: usize = 8;

/// The expression of `s` a call staging its arguments may sit at: an expression statement's,
/// a `let`'s (not a tuple's), an assignment's value, an `if`'s whole condition or a `return`'s
/// value.
fn site(s: &V2Stmt) -> Option<&V2Expr> {
    match s {
        V2Stmt::Expr { expr: e, .. }
        | V2Stmt::If { cond: e, .. }
        | V2Stmt::Return { value: Some(e), .. }
        | V2Stmt::Let {
            init: e,
            tuple: None,
            ..
        }
        | V2Stmt::Assign {
            value: e,
            op: V2AssignOp::Set,
            ..
        } => Some(e),
        _ => None,
    }
}

/// [`site`], mutably.
fn site_mut(s: &mut V2Stmt) -> Option<&mut V2Expr> {
    match s {
        V2Stmt::Expr { expr: e, .. }
        | V2Stmt::If { cond: e, .. }
        | V2Stmt::Return { value: Some(e), .. }
        | V2Stmt::Let {
            init: e,
            tuple: None,
            ..
        }
        | V2Stmt::Assign {
            value: e,
            op: V2AssignOp::Set,
            ..
        } => Some(e),
        _ => None,
    }
}

/// The call of the site of `s` (under `!` and `?`) whose last argument may stage the call's
/// arguments.
#[must_use]
pub fn staged_call(s: &V2Stmt) -> Option<&V2Expr> {
    let mut e = site(s)?;
    loop {
        match e {
            V2Expr::Unary {
                op: V2UnaryOp::Not,
                inner,
                ..
            }
            | V2Expr::Try { inner, .. } => e = inner,
            V2Expr::Call { .. } | V2Expr::MethodCall { .. } => return Some(e),
            _ => return None,
        }
    }
}

/// [`staged_call`], mutably: the call's arguments.
fn staged_args_mut(s: &mut V2Stmt) -> Option<&mut Vec<CallArg>> {
    let mut e = site_mut(s)?;
    loop {
        match e {
            V2Expr::Unary {
                op: V2UnaryOp::Not,
                inner,
                ..
            }
            | V2Expr::Try { inner, .. } => e = inner,
            V2Expr::Call { args, .. } | V2Expr::MethodCall { args, .. } => return Some(args),
            _ => return None,
        }
    }
}

/// Whether `e` is a `temps(..)` form.
#[must_use]
pub fn is_staged_temps(e: &V2Expr) -> bool {
    matches!(e, V2Expr::Call { callee, .. } if matches!(callee.as_ref(), V2Expr::Ident(_, n) if n == TEMPS))
}

/// Whether `e` reads a temp (`temp[N]`, or the word `temp` at all).
#[must_use]
pub fn reads_temp(e: &V2Expr) -> bool {
    let mut found = false;
    walk_expr(e, &mut |x| {
        found |= matches!(x, V2Expr::Ident(_, n) if n == "temp");
    });
    found
}

/// Rewrites each statement of `list` (not of the lists nested in it) whose call stages its
/// arguments with `temps(v0, .., vn-1)` to `temp[0] = v0; ..` and the statement with the
/// pass-through `temps`, and refuses a `temps(..)` anywhere else.
pub(crate) fn expand_staged_temps(list: &mut Vec<V2Stmt>) -> Result<()> {
    let mut out: Vec<V2Stmt> = Vec::with_capacity(list.len());
    for mut s in std::mem::take(list) {
        let mut staged: Vec<V2Stmt> = Vec::new();
        if let Some(args) = staged_args_mut(&mut s)
            && let Some(last) = args.last_mut()
            && is_staged_temps(&last.value)
        {
            let V2Expr::Call {
                span,
                type_args,
                args: values,
                ..
            } = &mut last.value
            else {
                unreachable!("is_staged_temps matched a call");
            };
            let span = *span;
            if !type_args.is_empty() {
                return Err(Error::at(span, "'temps(..)' takes no type arguments"));
            }
            if values.is_empty() || values.len() > MAX_STAGED {
                return Err(Error::at(
                    span,
                    format!(
                        "'temps(..)' stages one to {MAX_STAGED} argument words in 'temp[0]'..'temp[7]', not {}",
                        values.len()
                    ),
                ));
            }
            for (i, v) in std::mem::take(values).into_iter().enumerate() {
                if reads_temp(&v.value) {
                    return Err(Error::at(
                        v.span,
                        "'temps(..)' writes its words in order, each before the next value is read, so a value cannot read a temp: copy it to a local first",
                    ));
                }
                if is_nested_staged(&v.value) {
                    return Err(Error::at(
                        v.span,
                        "a 'temps(..)' value cannot stage another call's arguments: call it first ('let x = ..;')",
                    ));
                }
                let at = v.span;
                staged.push(V2Stmt::Assign {
                    span: at,
                    target: V2Expr::Index {
                        span: at,
                        base: Box::new(V2Expr::Ident(at, "temp".to_owned())),
                        index: Box::new(V2Expr::Int(at, i as i64)),
                    },
                    op: V2AssignOp::Set,
                    value: v.value,
                    pad4: None,
                });
            }
            last.value = V2Expr::Ident(span, STAGED.to_owned());
        }
        let mut stray = None;
        for e in stmt_exprs(&s) {
            walk_expr(e, &mut |x| {
                if stray.is_none() && is_staged_temps(x) {
                    stray = Some(x.span());
                }
            });
        }
        if let Some(at) = stray {
            return Err(Error::at(
                at,
                "'temps(..)' stages a call's arguments in the temps: write it as the last argument of the call of an expression statement, 'let', an assignment's value, an 'if's whole condition or a 'return's value",
            ));
        }
        out.extend(staged);
        out.push(s);
    }
    *list = out;
    Ok(())
}

/// Whether `e` holds a `temps(..)` form.
fn is_nested_staged(e: &V2Expr) -> bool {
    let mut found = false;
    walk_expr(e, &mut |x| found |= is_staged_temps(x));
    found
}
