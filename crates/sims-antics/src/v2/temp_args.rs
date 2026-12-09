//! Words staged in the temps before a statement: a Headline's index,
//! `Headline::..add_index(n)` (v3.1 Wave 4A), and the lifter's intermediate pass-throughs
//! `f(.., temps)` and `f(.., temps(v0, .., vn-1))`.
//!
//! `unsafe { call_with_temps!(<call>) }` (v3.2 Wave 6G-1, [`CALL_WITH_TEMPS`]) is the one
//! pass-through a user's file writes: the call names no word, and the caller stores the words
//! with `temp[N] = ..;` itself. v3.2 Wave 6G-3 deleted the call overloading `f(.., temps)`
//! and `f(.., temps(..))` from the language: a user's file that passes `temps` or `temps(..)`
//! as a call argument is refused ([`retired_pass_through`], [`retired_staged`]), pointing to
//! `call_with_temps!` or to the typed call.
//!
//! The lifter still writes both forms between its passes, under
//! [`crate::v2::LiftSyntaxGuard`] alone, and its last passes rewrite each one (the typed call,
//! else `call_with_temps!`), so its final build, which runs without the guard, never sees one.
//! There, a call whose callee takes its arguments in the temps (`call ID(temps)`: the
//! pass-through `f(temps)`, or an argless tree or library call) reads `temp[0]..` as its
//! caller left them. `temps(v0, .., vn-1)` as the last argument of such a call names the words
//! it passes: the statement holding the call (an expression statement, `let`, an assignment's
//! value, an `if`'s whole condition or a `return`'s value, under `!` and `?`) is
//! `temp[0] = v0; .. temp[n-1] = vn-1;` and then the statement with the pass-through `temps`
//! in its place, so the form builds exactly the nodes that spelling builds.
//!
//! A word that is its own register (a `#[temp(i)]` binding at place `i`, or `temp[i]` itself)
//! is passed as it stands, with no store (v3.1 Wave 4B): the words staged on branches before
//! the call are named by their bindings.
//!
//! The other words are written in order, each before the next value is evaluated, so no value
//! reads a temp (it would read the word an earlier value wrote, not the caller's), and no value
//! after the first calls anything but `random(..)` (a tree, helper or builtin may read the
//! words already staged) or reads a dynamic-sprite flag by a computed index (staged in
//! `temp[0]`). A call takes one to eight words, and `temps(..)` anywhere else is
//! refused.
//!
//! The word `temps` stays reserved in every file: a helper, tree or import named `temps`, or a
//! `#[temp(N)]` binding of that name, is refused, so a file reads the same with the guard and
//! without it.
//!
//! In the same way, the statement holding `Headline::..add_index(n)` is `temp[0] = n;` and
//! then the statement with the Headline's `HeadlineFlags::AddTemp0` bit set (the primitive
//! adds `temp[0]` to its icon index).

use crate::error::{Error, Result, Span};
use crate::v2::analysis::ast_walk::{stmt_blocks, stmt_exprs, walk_expr};
use crate::v2::ast::{CallArg, V2AssignOp, V2Expr, V2Stmt, V2UnaryOp};

/// The lifter's pass-through word: `f(temps)` and `f(temps(v0, .., vn-1))`.
pub const TEMPS: &str = "temps";

/// Whether this thread accepts the lifter's pass-throughs `f(temps)` and `f(temps(..))`
/// ([`crate::v2::LiftSyntaxGuard`]): v3.2 Wave 6G-3 refuses both in a user's file.
#[must_use]
pub fn pass_through_allowed() -> bool {
    crate::v2::lift_syntax_allowed()
}

/// The refusal of the bare pass-through `temps` at `at` in a user's file (v3.2 Wave 6G-3).
#[must_use]
pub fn retired_pass_through(at: Span) -> Error {
    Error::at(
        at,
        "'temps' no longer passes the caller's temps as a call's arguments (v3.2 Wave 6G-3): write the call inside 'unsafe { call_with_temps!(..) }' ('unsafe { call_with_temps!(self.f(sim)) }'), or pass its arguments by name",
    )
}

/// The refusal of the staged pass-through `temps(..)` at `at` in a user's file (v3.2 Wave
/// 6G-3).
#[must_use]
pub fn retired_staged(at: Span) -> Error {
    Error::at(
        at,
        "'temps(..)' no longer stages a call's arguments in the temps (v3.2 Wave 6G-3): pass the arguments by name ('self.f(sim, a, b)'), or store them and pass the temps explicitly ('unsafe { temp[0] = a; temp[1] = b; call_with_temps!(self.f(sim)) }')",
    )
}

/// What `temps(..)` leaves in the call: the pass-through `temps`, under a name no source can
/// spell, so a binding or `const` named `temps` does not take it (and a message that names it
/// names the form).
pub(crate) const STAGED: &str = "temps(..)";

/// The explicit pass-through `call_with_temps!(<call>)` (v3.2 Wave 6G-1): its name.
///
/// Inside `unsafe { }` only, `call_with_temps!(f(sim))` is the call `call ID(temps)`: the
/// callee reads its arguments from the caller's `temp[0]..` as they stand, whatever its
/// parameter list says. The call names its Sim, its context and its `#[stack_obj]` arguments,
/// and no value word. The parser leaves the call with [`WITH_TEMPS`] as its last argument, so
/// every analysis sees the shape of the pass-through `f(temps)`, and lowering builds the same
/// node.
pub const CALL_WITH_TEMPS: &str = "call_with_temps";

/// What `call_with_temps!(f(..))` leaves in the call: its last argument, under a name no
/// source can spell.
pub const WITH_TEMPS: &str = "call_with_temps!";

/// The [`WITH_TEMPS`] argument at `span`.
#[must_use]
pub fn with_temps_marker(span: Span) -> CallArg {
    CallArg {
        span,
        value: V2Expr::Ident(span, WITH_TEMPS.to_owned()),
    }
}

/// Whether `e` is the [`WITH_TEMPS`] argument.
#[must_use]
pub fn is_with_temps_marker(e: &V2Expr) -> bool {
    matches!(e, V2Expr::Ident(_, n) if n == WITH_TEMPS)
}

/// Whether `e` is a `call_with_temps!(..)` call: a call whose last argument is [`WITH_TEMPS`].
#[must_use]
pub fn is_call_with_temps(e: &V2Expr) -> bool {
    matches!(e, V2Expr::Call { args, .. } | V2Expr::MethodCall { args, .. }
        if args.last().is_some_and(|a| is_with_temps_marker(&a.value)))
}

/// The Headline step that adds a staged word to the icon index.
pub const ADD_INDEX: &str = "add_index";

/// What `.add_index(n)` leaves in the chain once `n` is staged: the bit alone, under a name no
/// source can spell.
pub(crate) const ADD_INDEX_STAGED: &str = "add_index(..)";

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
        | V2Stmt::Assign { value: e, .. } => Some(e),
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
        | V2Stmt::Assign { value: e, .. } => Some(e),
        _ => None,
    }
}

/// `e` under `!` and `?`.
fn under(mut e: &V2Expr) -> &V2Expr {
    while let V2Expr::Unary {
        op: V2UnaryOp::Not,
        inner,
        ..
    }
    | V2Expr::Try { inner, .. } = e
    {
        e = inner;
    }
    e
}

/// [`under`], mutably.
fn under_mut(mut e: &mut V2Expr) -> &mut V2Expr {
    loop {
        match e {
            V2Expr::Unary {
                op: V2UnaryOp::Not,
                inner,
                ..
            }
            | V2Expr::Try { inner, .. } => e = inner,
            other => return other,
        }
    }
}

/// The call of the site of `s` (under `!` and `?`) whose last argument may stage the call's
/// arguments.
#[must_use]
pub fn staged_call(s: &V2Stmt) -> Option<&V2Expr> {
    let e = under(site(s)?);
    matches!(e, V2Expr::Call { .. } | V2Expr::MethodCall { .. }).then_some(e)
}

/// The words the statement `s` stages before it runs, by place: each `temps(..)` value and
/// an `.add_index(n)` (word 0). A value that is its word as it stands stores nothing, but is
/// listed all the same.
#[must_use]
pub fn staged_words(s: &V2Stmt) -> Vec<(usize, &V2Expr)> {
    let mut words = Vec::new();
    if let Some(V2Expr::Call { args, .. } | V2Expr::MethodCall { args, .. }) = staged_call(s)
        && let Some(V2Expr::Call { args: values, .. }) =
            args.last().map(|a| &a.value).filter(|v| is_staged_temps(v))
    {
        words.extend(values.iter().map(|v| &v.value).enumerate());
    }
    let mut cur = site(s).map(under);
    while let Some(V2Expr::MethodCall {
        receiver,
        method,
        args,
        ..
    }) = cur
    {
        if method == ADD_INDEX && args.len() == 1 {
            words.push((0, &args[0].value));
        }
        cur = Some(receiver);
    }
    words
}

/// [`staged_call`], mutably: the call's arguments.
pub fn staged_args_mut(s: &mut V2Stmt) -> Option<&mut Vec<CallArg>> {
    match under_mut(site_mut(s)?) {
        V2Expr::Call { args, .. } | V2Expr::MethodCall { args, .. } => Some(args),
        _ => None,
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

/// The first call in `e` other than a draw (`random(..)`, the builtin: a draw writes its
/// destination and reads no temp), which may read the temps, or the first dynamic-sprite read
/// whose index the lowering stages in `temp[0]`.
#[must_use]
pub fn call_other_than_draw(e: &V2Expr) -> Option<Span> {
    let mut at = None;
    walk_expr(e, &mut |x| {
        let call = match x {
            V2Expr::Call { callee, .. } => !crate::v2::temp_bindings::is_draw(callee),
            V2Expr::MethodCall { .. } | V2Expr::Closure { .. } => true,
            // The binding names are registers by now (`expand_temp_bindings` runs first).
            _ => crate::v2::temp_bindings::stages_sprite_index(x, ""),
        };
        if call && at.is_none() {
            at = Some(x.span());
        }
    });
    at
}

/// The first `temps(..)` form in `e`, closure bodies included.
#[must_use]
pub fn staged_form_in(e: &V2Expr) -> Option<Span> {
    let mut at = None;
    walk_expr(e, &mut |x| {
        if at.is_some() {
            return;
        }
        if is_staged_temps(x) {
            at = Some(x.span());
        } else if let V2Expr::Closure { body, .. } = x {
            at = staged_form_in_stmts(body);
        }
    });
    at
}

/// The first `temps(..)` form in `list`, nested statements and closure bodies included.
fn staged_form_in_stmts(list: &[V2Stmt]) -> Option<Span> {
    list.iter().find_map(|s| {
        stmt_exprs(s)
            .into_iter()
            .find_map(staged_form_in)
            .or_else(|| stmt_blocks(s).into_iter().find_map(staged_form_in_stmts))
    })
}

/// Refuses a `temps(..)` form in `e`, which no statement stages: `what` says where it is.
pub(crate) fn refuse_staged_in(e: &V2Expr, what: &str) -> Result<()> {
    match staged_form_in(e) {
        Some(at) => Err(Error::at(
            at,
            format!(
                "'temps(..)' stages a call's arguments before its statement, and {what} has none: write the stores ('temp[0] = ..;') or a block"
            ),
        )),
        None => Ok(()),
    }
}

/// Refuses an item named `temps`, which a lifter's `temps(..)` would reach: `what` says what
/// it is.
pub(crate) fn refuse_named_temps(name: &str, at: Span, what: &str) -> Result<()> {
    if name == TEMPS {
        return Err(Error::at(
            at,
            format!(
                "{what} cannot be named 'temps': the word is reserved for the lifter's pass-through"
            ),
        ));
    }
    Ok(())
}

/// Rewrites each statement of `list` (not of the lists nested in it) whose call stages its
/// arguments with `temps(v0, .., vn-1)` to `temp[0] = v0; ..` and the statement with the
/// pass-through `temps`, and each whose Headline adds `.add_index(n)` to `temp[0] = n;` and
/// the statement with the bit alone. Refuses a `temps(..)` anywhere else (a user's file
/// never reaches here with one: the parser refuses it, [`pass_through_allowed`]).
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
                if own_word(&v.value, i) {
                    // The word already holds its value (a `#[temp(i)]` binding at its own
                    // place): nothing to store.
                    continue;
                }
                if reads_temp(&v.value) {
                    return Err(Error::at(
                        v.span,
                        "'temps(..)' writes its words in order, each before the next value is read, so a value cannot read a temp: copy it to a local first",
                    ));
                }
                if let Some(at) = staged_form_in(&v.value) {
                    return Err(Error::at(
                        at,
                        "a 'temps(..)' value cannot stage another call's arguments: call it first ('let x = ..;')",
                    ));
                }
                if i > 0
                    && let Some(at) = call_other_than_draw(&v.value)
                {
                    return Err(Error::at(
                        at,
                        "'temps(..)' writes its words in order, and a call in a value after the first may read the words already written: copy the value to a local first ('let x = ..;')",
                    ));
                }
                staged.push(temp_store(i, v.span, v.value));
            }
            last.value = V2Expr::Ident(span, STAGED.to_owned());
        }
        if let Some(e) = site_mut(&mut s)
            && let Some((at, n)) = take_add_index(under_mut(e))?
        {
            if let Some(at) = staged_form_in(&n) {
                return Err(Error::at(
                    at,
                    "an '.add_index(n)' value cannot stage a call's arguments: call it first ('let x = ..;')",
                ));
            }
            staged.push(temp_store(0, at, n));
        }
        let mut stray = None;
        for e in stmt_exprs(&s) {
            stray = stray.or_else(|| staged_form_in(e));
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

/// Whether `e` is `temp[i]` itself (a word passed as it stands, as a `#[temp(i)]` binding at
/// place `i` desugars to).
fn own_word(e: &V2Expr, i: usize) -> bool {
    matches!(
        e,
        V2Expr::Index { base, index, .. }
            if matches!(base.as_ref(), V2Expr::Ident(_, n) if n == "temp")
                && matches!(index.as_ref(), V2Expr::Int(_, n) if usize::try_from(*n) == Ok(i))
    )
}

/// `temp[i] = value;`.
fn temp_store(i: usize, at: Span, value: V2Expr) -> V2Stmt {
    V2Stmt::Assign {
        span: at,
        target: V2Expr::Index {
            span: at,
            base: Box::new(V2Expr::Ident(at, "temp".to_owned())),
            index: Box::new(V2Expr::Int(at, i as i64)),
        },
        op: V2AssignOp::Set,
        value,
        pad4: None,
    }
}

/// Takes `n` out of the `.add_index(n)` step of the Headline chain `e`, leaving the bit alone
/// ([`ADD_INDEX_STAGED`]): the step's span and `n`. A step with another arity is left for the
/// lowering's error, and a second step refused.
fn take_add_index(e: &mut V2Expr) -> Result<Option<(Span, V2Expr)>> {
    if crate::v2::lower::extract_builder_chain(e).is_none_or(|c| c.noun != "Headline") {
        return Ok(None);
    }
    let mut taken: Option<(Span, V2Expr)> = None;
    let mut cur = e;
    while let V2Expr::MethodCall {
        span,
        receiver,
        method,
        args,
        type_args,
    } = cur
    {
        if method == ADD_INDEX && args.len() == 1 && type_args.is_empty() {
            if taken.is_some() {
                return Err(Error::at(
                    *span,
                    "Headline: the index is added twice (two '.add_index()' steps)",
                ));
            }
            let n = args.pop().expect("one argument").value;
            *method = ADD_INDEX_STAGED.to_owned();
            // The steps run outermost last: the first one written is the innermost.
            taken = Some((*span, n));
        }
        cur = receiver;
    }
    Ok(taken)
}
