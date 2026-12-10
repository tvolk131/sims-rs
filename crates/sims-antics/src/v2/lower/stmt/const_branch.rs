//! A `match` or `if` in a call's constant argument (v3.2 Wave 6F-1):
//! `Anim::new(match slot_1 { 0 => 3, 1 => 7, _ => panic!() }).flags(f).play();` is the call
//! in each arm, `match slot_1 { 0 => { Anim::new(3).flags(f).play(); } .. _ => { panic!(); } }`,
//! and builds that form's bytes, with no temp or local of its own.
//!
//! The call is a statement (`call;`, `call?;`, `assert!(call);`), a test in an `if`
//! condition (an operand of `!`, `&&`, `||` or a comparison), or a `return`'s value. A branch
//! in an argument of a tree (a frame word the call takes at run time) is a value, and leaves
//! the call as written. Otherwise the statement is lowered as
//! written first, and kept when it builds; when it does not (an argument the call takes as a
//! constant: an animation, a sound, a GUID, a tree), the call is distributed (in a condition,
//! the call the error is in), only when
//! - one argument of the call (of its constructor, a builder method or its terminal method)
//!   is a `match` / `if` expression whose arms, through `else if` and nested branches, are
//!   pure values or leave (`panic!()`, `return`, a block that leaves on every path), at least
//!   one arm is a value, and every `match` covers every value (`_`, or each variant of a
//!   closed enum): the call as written runs on every path;
//! - an arm that leaves stands only where the call is a statement or the whole `return`
//!   value (`match s { P => { return call(v); } _ => { panic!(); } }`): in a condition the
//!   test would move ahead of the operands before the call;
//! - the call's other arguments and its receiver are pure (no call, `?`, closure or block):
//!   each arm evaluates them again, after the test; with an arm that leaves, they also read
//!   nothing that may fault (an index, a division, another object's field), which the call
//!   as written does before the test and that arm skips;
//! - the `match` scrutinee and the `if` conditions are pure: the test runs before the
//!   arguments to its left, which the call as written evaluates first;
//! - no arm names a local the call writes (`&mut x`).
//!
//! A call that breaks a rule is refused with the error it has as written, followed by the
//! rule it breaks. An error the branch does not cause stands in each arm's call, as written.
//!
//! A builtin or builder statement whose one `match` / `if` operand has only constant arms
//! (ending in `_`) is split before this, by `split_inline_specialization`, to the same form;
//! one with two such operands is left to this rule, which refuses it.

use super::*;

/// How many calls one tree may put in the arms of their constant arguments. A tree that
/// builds puts far fewer (each arm emits at least the call's node, and a tree holds at most a
/// few hundred); the bound stops a failing build whose nested helpers each distribute from
/// trying both forms at every level.
pub(in crate::v2::lower) const CONST_BRANCH_BUDGET: u32 = 1024;

/// Whether `e` is a branch the rule distributes: a `match` or `if` expression.
fn is_branch(e: &V2Expr) -> bool {
    matches!(e, V2Expr::Match { .. } | V2Expr::If { .. })
}

/// The argument lists of the call chain `e` (`A::new(a).m(b).t(c)`, `obj.f(a)`, `f(a)`),
/// outermost first, and the receiver at its root that is no call (`obj`), if any.
fn chain_parts(e: &V2Expr) -> Option<(Vec<&[CallArg]>, Option<&V2Expr>)> {
    let mut lists = Vec::new();
    let mut cur = e;
    loop {
        match cur {
            V2Expr::MethodCall { receiver, args, .. } => {
                lists.push(args.as_slice());
                cur = receiver;
            }
            V2Expr::Call { args, .. } => {
                lists.push(args.as_slice());
                return Some((lists, None));
            }
            other => return (!lists.is_empty()).then_some((lists, Some(other))),
        }
    }
}

/// The argument `arg` of the argument list `list` of the call chain `e` ([`chain_parts`]).
fn arg_at_mut(e: &mut V2Expr, list: usize, arg: usize) -> Option<&mut V2Expr> {
    let mut cur = e;
    for _ in 0..list {
        let V2Expr::MethodCall { receiver, .. } = cur else {
            return None;
        };
        cur = receiver;
    }
    match cur {
        V2Expr::MethodCall { args, .. } | V2Expr::Call { args, .. } => {
            args.get_mut(arg).map(|a| &mut a.value)
        }
        _ => None,
    }
}

/// The call of the chain `e` whose argument list is `list` ([`chain_parts`]).
fn call_at(e: &V2Expr, list: usize) -> &V2Expr {
    let mut cur = e;
    for _ in 0..list {
        if let V2Expr::MethodCall { receiver, .. } = cur {
            cur = receiver;
        }
    }
    cur
}

/// The branches among the arguments of the call chain `e`, each `(list, arg)`.
fn branch_args(e: &V2Expr) -> Vec<(usize, usize)> {
    let Some((lists, _)) = chain_parts(e) else {
        return Vec::new();
    };
    lists
        .iter()
        .enumerate()
        .flat_map(|(l, args)| {
            args.iter()
                .enumerate()
                .filter(|(_, a)| is_branch(&a.value))
                .map(move |(i, _)| (l, i))
        })
        .collect()
}

/// Whether evaluating `e` has no effect and reads the same before and after a pure test: a
/// literal, a name, a path, and fields, indexes, operators and tuples of those.
fn pure(e: &V2Expr) -> bool {
    match e {
        V2Expr::Int(..)
        | V2Expr::Bool(..)
        | V2Expr::Str(..)
        | V2Expr::Ident(..)
        | V2Expr::Path(..) => true,
        V2Expr::Tuple(_, items) | V2Expr::Array(_, items) => items.iter().all(pure),
        V2Expr::Field { base, .. } => pure(base),
        V2Expr::Index { base, index, .. } => pure(base) && pure(index),
        V2Expr::Deref { inner, .. }
        | V2Expr::Unary { inner, .. }
        | V2Expr::Unsafe { inner, .. } => pure(inner),
        V2Expr::Binary { lhs, rhs, .. } => pure(lhs) && pure(rhs),
        _ => false,
    }
}

/// [`pure`] for an argument, which may also lend a pure place (`&mut ev`): the call writes it
/// once, in whichever arm runs.
fn pure_arg(e: &V2Expr) -> bool {
    match e {
        V2Expr::MutRef { inner, .. } => pure(inner),
        other => pure(other),
    }
}

/// The tests (`match` scrutinees, `if` conditions) and the leaves (values, diverging blocks) of
/// the branch `e`, through nested branches.
fn branch_parts<'e>(e: &'e V2Expr, tests: &mut Vec<&'e V2Expr>, leaves: &mut Vec<&'e V2Expr>) {
    match e {
        V2Expr::Match {
            scrutinee, arms, ..
        } => {
            tests.push(scrutinee);
            for a in arms {
                branch_parts(&a.value, tests, leaves);
            }
        }
        V2Expr::If {
            cond,
            then_value,
            else_value,
            ..
        } => {
            tests.push(cond);
            branch_parts(then_value, tests, leaves);
            branch_parts(else_value, tests, leaves);
        }
        other => leaves.push(other),
    }
}

/// The branch `e` with each leaf value `v` as `leaf(v)`: an expression.
fn branch_expr(e: &V2Expr, leaf: &dyn Fn(&V2Expr) -> V2Expr) -> V2Expr {
    match e {
        V2Expr::Match {
            span,
            scrutinee,
            arms,
        } => V2Expr::Match {
            span: *span,
            scrutinee: scrutinee.clone(),
            arms: arms
                .iter()
                .map(|a| MatchExprArm {
                    span: a.span,
                    pattern: a.pattern.clone(),
                    value: branch_expr(&a.value, leaf),
                })
                .collect(),
        },
        V2Expr::If {
            span,
            cond,
            then_value,
            else_value,
        } => V2Expr::If {
            span: *span,
            cond: cond.clone(),
            then_value: Box::new(branch_expr(then_value, leaf)),
            else_value: Box::new(branch_expr(else_value, leaf)),
        },
        V2Expr::Block { .. } => e.clone(),
        value => leaf(value),
    }
}

/// The branch `e` as statements, with each leaf value `v` as the statement `leaf(v)`, and a
/// diverging block as its statements: `match s { P => { leaf(v); } .. }`, `if c { .. } else
/// if .. { .. } else { .. }`.
fn branch_stmt(e: &V2Expr, leaf: &dyn Fn(&V2Expr) -> V2Stmt) -> Vec<V2Stmt> {
    match e {
        V2Expr::Match {
            span,
            scrutinee,
            arms,
        } => vec![V2Stmt::Match {
            span: *span,
            scrutinee: (**scrutinee).clone(),
            arms: arms
                .iter()
                .map(|a| MatchArm {
                    span: a.span,
                    pattern: a.pattern.clone(),
                    body: branch_stmt(&a.value, leaf),
                })
                .collect(),
        }],
        V2Expr::If {
            span,
            cond,
            then_value,
            else_value,
        } => vec![V2Stmt::If {
            span: *span,
            cond: (**cond).clone(),
            then_body: branch_stmt(then_value, leaf),
            else_body: branch_stmt(else_value, leaf),
        }],
        V2Expr::Block { body, .. } => body.clone(),
        value => vec![leaf(value)],
    }
}

/// The call a statement `call;` / `call?;` / `assert!(call);` makes, and the `?` around it.
fn stmt_call(expr: &V2Expr) -> (&V2Expr, Option<(Span, bool)>) {
    match expr {
        V2Expr::Try {
            span,
            inner,
            assert,
        } => (inner, Some((*span, *assert))),
        other => (other, None),
    }
}

/// Whether an argument the call evaluates before the test may be skipped by an arm that
/// leaves: a read that cannot fault (a literal, a name, a path, a field of `self`, and `!`,
/// `-` and operators other than `/` and `%` of those). An index, a dereference, a division or
/// another object's field may fault, which the call as written does before the test, and an
/// arm that leaves would skip.
fn skip_safe(e: &V2Expr) -> bool {
    match e {
        V2Expr::Int(..)
        | V2Expr::Bool(..)
        | V2Expr::Str(..)
        | V2Expr::Ident(..)
        | V2Expr::Path(..) => true,
        V2Expr::Tuple(_, items) | V2Expr::Array(_, items) => items.iter().all(skip_safe),
        V2Expr::Field { base, .. } => matches!(base.as_ref(), V2Expr::Ident(_, b) if b == "self"),
        V2Expr::Unary { inner, .. } | V2Expr::MutRef { inner, .. } => skip_safe(inner),
        V2Expr::Binary { lhs, op, rhs, .. } => {
            !matches!(op, V2BinOp::Div | V2BinOp::Mod) && skip_safe(lhs) && skip_safe(rhs)
        }
        _ => false,
    }
}

/// The calls with a branch among their arguments that the test `e` makes, in source order:
/// `e` itself, or the operands of `!`, `?`, or a binary operator in it.
fn test_calls<'e>(e: &'e V2Expr, out: &mut Vec<&'e V2Expr>) {
    if !branch_args(e).is_empty() {
        out.push(e);
        return;
    }
    match e {
        V2Expr::Unary { inner, .. } | V2Expr::Try { inner, .. } => test_calls(inner, out),
        V2Expr::Binary { lhs, rhs, .. } => {
            test_calls(lhs, out);
            test_calls(rhs, out);
        }
        _ => {}
    }
}

/// The call of [`test_calls`] that starts at `at`, to replace.
fn test_call_at_mut(e: &mut V2Expr, at: Span) -> Option<&mut V2Expr> {
    if !branch_args(e).is_empty() {
        return (e.span() == at).then_some(e);
    }
    match e {
        V2Expr::Unary { inner, .. } | V2Expr::Try { inner, .. } => test_call_at_mut(inner, at),
        V2Expr::Binary { lhs, rhs, .. } => {
            let mut found = Vec::new();
            test_calls(lhs, &mut found);
            if found.iter().any(|c| c.span() == at) {
                test_call_at_mut(lhs, at)
            } else {
                test_call_at_mut(rhs, at)
            }
        }
        _ => None,
    }
}

/// The calls of `stmt` that hold a branch among their arguments, if the statement is a site
/// of the rule (an expression statement, an `if`'s condition, a `return`'s value).
fn site_calls(stmt: &V2Stmt) -> Vec<&V2Expr> {
    let mut out = Vec::new();
    match stmt {
        V2Stmt::Expr { expr, .. } => {
            let (call, _) = stmt_call(expr);
            if !branch_args(call).is_empty() {
                out.push(call);
            }
        }
        V2Stmt::If { cond, .. } => test_calls(cond, &mut out),
        V2Stmt::Return {
            value: Some(value),
            bare_error: false,
            ..
        } => test_calls(value, &mut out),
        _ => {}
    }
    out
}

/// The call among `calls` (in source order) that the error at `at` is in: the last that starts
/// at or before it, or else the first.
fn failing_call<'e>(calls: &[&'e V2Expr], at: Option<Span>) -> &'e V2Expr {
    let key = |s: Span| (s.line, s.column);
    at.and_then(|at| {
        calls
            .iter()
            .rev()
            .find(|c| key(c.span()) <= key(at))
            .copied()
    })
    .unwrap_or(calls[0])
}

/// The object facts a statement's lowering records outside the lowerer (interned strings,
/// inherit calls, the condition negations and attribute indices it notes), which a build that
/// fails must not leave behind.
pub(in crate::v2::lower) struct EnvFacts {
    dialog_strings: Rc<DialogStringTable>,
    inherit_calls: Rc<InheritCallFacts>,
    self_attr_indices: BTreeSet<i64>,
    negations: BTreeMap<(usize, usize, String), bool>,
    judged_extern_read: bool,
}

impl EnvFacts {
    pub(in crate::v2::lower) fn take(env: &ObjectEnv<'_>) -> Self {
        Self {
            dialog_strings: env.dialog_strings.borrow().clone(),
            inherit_calls: env.inherit_calls.borrow().clone(),
            self_attr_indices: env.self_attr_indices.borrow().clone(),
            negations: env.negations.borrow().clone(),
            judged_extern_read: env.judged_extern_read.get(),
        }
    }

    pub(in crate::v2::lower) fn restore(self, env: &ObjectEnv<'_>) {
        *env.dialog_strings.borrow_mut() = self.dialog_strings;
        *env.inherit_calls.borrow_mut() = self.inherit_calls;
        *env.self_attr_indices.borrow_mut() = self.self_attr_indices;
        *env.negations.borrow_mut() = self.negations;
        env.judged_extern_read.set(self.judged_extern_read);
    }
}

impl TreeLowerer<'_> {
    /// Whether the call `e` takes its arguments at run time: a call of a tree (`self.t(..)`,
    /// `t(..)`), whose parameters are frame words. A branch there is a value the call takes
    /// as written, so the call is no site of the rule. (An inline helper's parameter that is
    /// not `const` may still reach a constant position: `animate(clip)` builds
    /// `Anim::new(clip)`.)
    fn runtime_call(&self, e: &V2Expr) -> bool {
        let name = match e {
            V2Expr::MethodCall {
                receiver, method, ..
            } if matches!(receiver.as_ref(), V2Expr::Ident(_, r) if r == "self") => method,
            V2Expr::Call { callee, .. } => match callee.as_ref() {
                V2Expr::Ident(_, n) => n,
                _ => return false,
            },
            _ => return false,
        };
        self.in_object_scope && self.env.trees.contains_key(name.as_str())
    }

    /// Whether every `match` of the branch `e` covers every value (a `_` arm, every variant of
    /// a closed enum): each arm's call stands for the call, which runs on every path.
    fn branch_exhaustive(&self, e: &V2Expr) -> bool {
        match e {
            V2Expr::Match {
                scrutinee, arms, ..
            } => {
                let as_stmt: Vec<MatchArm> = arms
                    .iter()
                    .map(|a| MatchArm {
                        span: a.span,
                        pattern: a.pattern.clone(),
                        body: Vec::new(),
                    })
                    .collect();
                crate::v2::lower::matching::match_is_exhaustive(
                    scrutinee,
                    &as_stmt,
                    self.env,
                    &self.owner_module,
                    self.in_object_scope,
                ) && arms.iter().all(|a| self.branch_exhaustive(&a.value))
            }
            V2Expr::If {
                then_value,
                else_value,
                ..
            } => self.branch_exhaustive(then_value) && self.branch_exhaustive(else_value),
            _ => true,
        }
    }

    /// Lowers `stmt` with the call holding a `match` / `if` in a constant argument put in each
    /// arm (the module's rule) when the call does not build as written, and as written when it
    /// does; `false` when the statement holds no such call (the caller lowers it).
    ///
    /// The statement is lowered as written once, on a copy of the lowerer that is kept when it
    /// builds: a call that builds as written (a runtime argument) costs one lowering, however
    /// deep the helpers it inlines nest such calls of their own. A build that fails at every
    /// level distributes at most [`CONST_BRANCH_BUDGET`] calls of the tree.
    pub(in crate::v2::lower) fn distribute_const_branch(&mut self, stmt: &V2Stmt) -> Result<bool> {
        let span = crate::v2::specialize::stmt_span(stmt);
        if self.const_branch_trial == Some(span) {
            return Ok(false);
        }
        let mut calls = site_calls(stmt);
        calls.retain(|c| {
            branch_args(c)
                .iter()
                .any(|&(l, _)| !self.runtime_call(call_at(c, l)))
        });
        if calls.is_empty() {
            return Ok(false);
        }
        let outer = self.const_branch_trial;
        let facts = EnvFacts::take(self.env);
        let mut kept = self.clone();
        kept.const_branch_trial = Some(span);
        let whole = match kept.lower_stmt(stmt) {
            Ok(()) => {
                kept.const_branch_trial = outer;
                *self = kept;
                return Ok(true);
            }
            Err(e) => e,
        };
        drop(kept);
        facts.restore(self.env);
        // An `if` whose condition builds as written fails in its bodies: that error stands.
        let written = match stmt {
            V2Stmt::If { span, cond, .. } => {
                let trial = V2Stmt::If {
                    span: *span,
                    cond: cond.clone(),
                    then_body: Vec::new(),
                    else_body: Vec::new(),
                };
                let facts = EnvFacts::take(self.env);
                let mut tried = self.clone();
                tried.const_branch_trial = Some(*span);
                let cond_alone = tried.lower_stmt(&trial);
                drop(tried);
                facts.restore(self.env);
                match cond_alone {
                    Ok(()) => return Err(whole),
                    Err(e) => e,
                }
            }
            _ => whole,
        };
        let call = failing_call(&calls, written.span);
        // A refusal keeps the error the call as written has, and says why the branch does not
        // stand for the call in each arm.
        let refuse = |at: Span, why: &str| Error {
            span: written.span.or(Some(at)),
            message: format!(
                "{}; a 'match' / 'if' in a constant argument puts the call in each arm, but not here: {why} (at {at})",
                written.message
            ),
        };
        let branches = branch_args(call);
        let (lists, root) = chain_parts(call).expect("a call with arguments");
        if let [_, (l, a), ..] = branches[..] {
            return Err(refuse(
                lists[l][a].span,
                &format!(
                    "the call has {} branching arguments, and puts itself in the arms of one: write the 'match' around the call",
                    branches.len()
                ),
            ));
        }
        let (bl, ba) = branches[0];
        let branch = &lists[bl][ba].value;
        let others: Vec<&CallArg> = lists
            .iter()
            .enumerate()
            .flat_map(|(l, args)| {
                args.iter()
                    .enumerate()
                    .filter(move |(i, _)| (l, *i) != (bl, ba))
                    .map(|(_, a)| a)
            })
            .collect();
        if let Some(arg) = others.iter().find(|a| !pure_arg(&a.value)) {
            return Err(refuse(
                arg.span,
                "each arm evaluates the call's other arguments again, after the test, and this one has an effect (a call, '?', a closure or a block): bind it to a local first",
            ));
        }
        if let Some(root) = root.filter(|r| !pure(r)) {
            return Err(refuse(
                root.span(),
                "each arm evaluates the call's receiver again, after the test, and it has an effect (a call, '?', a closure or a block): bind it to a local first",
            ));
        }
        let (mut tests, mut leaves) = (Vec::new(), Vec::new());
        branch_parts(branch, &mut tests, &mut leaves);
        if let Some(test) = tests.into_iter().find(|t| !pure(t)) {
            return Err(refuse(
                test.span(),
                "the test runs before the call's other arguments, and this one has an effect (a call, '?', a closure or a block): bind it to a local first",
            ));
        }
        if !self.branch_exhaustive(branch) {
            return Err(refuse(
                branch.span(),
                "the call runs on every path, and this 'match' does not cover every value: end it with a '_' arm",
            ));
        }
        let mut leaves_arm = false;
        for leaf in &leaves {
            match leaf {
                V2Expr::Block { span, body } => {
                    if !stmts_unconditionally_diverge(
                        body,
                        self.env,
                        &self.owner_module,
                        self.in_object_scope,
                    ) {
                        return Err(refuse(
                            *span,
                            "an arm that is a block leaves on every path ('return', 'panic!()', 'break', 'continue')",
                        ));
                    }
                    leaves_arm = true;
                }
                v if !pure(v) => {
                    return Err(refuse(
                        v.span(),
                        "an arm is a constant or leaves ('panic!()', 'return'), and this one has an effect",
                    ));
                }
                _ => {}
            }
        }
        if leaves.iter().all(|v| matches!(v, V2Expr::Block { .. })) {
            return Err(refuse(
                branch.span(),
                "every arm leaves, so no arm makes the call: write the 'match' as a statement",
            ));
        }
        // An arm that leaves skips the call's other arguments, which the call as written
        // evaluates before the test: those must not fault (`1 / x`, `a[i]`).
        if leaves_arm {
            if let Some(arg) = others.iter().find(|a| !skip_safe(&a.value)) {
                return Err(refuse(
                    arg.span,
                    "an arm that leaves skips the call's other arguments, and this one may fault (an index, a division, another object's field): bind it to a local first",
                ));
            }
            if let Some(root) = root.filter(|r| !skip_safe(r)) {
                return Err(refuse(
                    root.span(),
                    "an arm that leaves skips the call's receiver, and it may fault (an index, a division, another object's field): bind it to a local first",
                ));
            }
        }
        // An arm that leaves stands where the call is a statement or the whole `return` value
        // (`match s { P => { return call(v); } _ => { panic!(); } }`); in a condition the test
        // would move ahead of the operands before the call.
        let returned = match stmt {
            V2Stmt::Return {
                value: Some(value), ..
            } => !branch_args(value).is_empty(),
            _ => false,
        };
        if leaves_arm && !returned && !matches!(stmt, V2Stmt::Expr { .. }) {
            return Err(refuse(
                branch.span(),
                "an arm that leaves ('panic!()', 'return') stands only where the call is a statement or the whole 'return' value: write the 'match' around the statement",
            ));
        }
        // A name an arm passes must not be one the call writes (`f(match s { .. => x }, &mut
        // x)`): as written the call reads it before writing it.
        let written_by_call = V2Stmt::Expr {
            span,
            expr: call.clone(),
        };
        if let Some(leaf) = leaves.iter().find(|v| match v {
            V2Expr::Ident(_, n) => {
                crate::v2::specialize::find_write(std::slice::from_ref(&written_by_call), n)
                    .is_some()
            }
            _ => false,
        }) {
            return Err(refuse(
                leaf.span(),
                "an arm names a local the call writes: bind its value to a local first",
            ));
        }
        let put = |leaf: &V2Expr| -> V2Expr {
            let mut each = call.clone();
            *arg_at_mut(&mut each, bl, ba).expect("the branch's argument") = leaf.clone();
            each
        };
        let out = match stmt {
            V2Stmt::Expr { span, expr } => {
                let (_, tried) = stmt_call(expr);
                let leaf = |v: &V2Expr| V2Stmt::Expr {
                    span: *span,
                    expr: match tried {
                        Some((tspan, assert)) => V2Expr::Try {
                            span: tspan,
                            inner: Box::new(put(v)),
                            assert,
                        },
                        None => put(v),
                    },
                };
                let mut stmts = branch_stmt(branch, &leaf);
                debug_assert_eq!(stmts.len(), 1, "a branch is one statement");
                stmts.remove(0)
            }
            V2Stmt::Return { span, .. } if returned && leaves_arm => {
                let leaf = |v: &V2Expr| V2Stmt::Return {
                    span: *span,
                    value: Some(put(v)),
                    bare_error: false,
                };
                let mut stmts = branch_stmt(branch, &leaf);
                debug_assert_eq!(stmts.len(), 1, "a branch is one statement");
                stmts.remove(0)
            }
            _ => {
                let mut out = stmt.clone();
                let at = call.span();
                let site = match &mut out {
                    V2Stmt::If { cond, .. } => test_call_at_mut(cond, at),
                    V2Stmt::Return {
                        value: Some(value), ..
                    } => test_call_at_mut(value, at),
                    _ => None,
                }
                .expect("the site found above");
                *site = branch_expr(branch, &put);
                out
            }
        };
        let left = self.branch_budget.get();
        if left == 0 {
            // Said once, at the innermost call it stops.
            const SPENT: &str = "calls in the arms of their constant arguments";
            if written.message.contains(SPENT) {
                return Err(written);
            }
            return Err(Error {
                span: written.span,
                message: format!(
                    "{}; the tree puts more than {CONST_BRANCH_BUDGET} {SPENT}, and this one is not: write the 'match' around the call",
                    written.message
                ),
            });
        }
        self.branch_budget.set(left - 1);
        self.lower_desugared_stmt(&out)?;
        Ok(true)
    }
}
