//! Where the cursor may differ from a handle's object, and the exits that leave a block.

use super::*;

impl Skew<'_> {
    /// The state after `list` at `path` (the list's own path) entered with `st` (`None` where
    /// no path reaches), jumps out of it carried to `targets`.
    pub(super) fn list(
        &self,
        list: &[V2Stmt],
        path: &mut Path,
        targets: &mut Vec<Target<Option<bool>>>,
        mut st: Option<bool>,
    ) -> Result<Option<bool>> {
        for (j, s) in list.iter().enumerate() {
            let Some(at) = st else { break };
            path.push(j);
            let at = at || self.restores.contains(path.as_slice());
            let out = self.stmt(s, path, targets, at);
            path.pop();
            st = out?;
        }
        Ok(st)
    }

    /// Whether a restore goes inside the statement at `path`.
    fn restores_inside(&self, path: &Path) -> bool {
        self.restores
            .iter()
            .any(|p| p.len() > path.len() && p.starts_with(path))
    }

    /// Refuses leaving `rest` with the fact holding, when `seen` observes the cursor after.
    pub(super) fn leave(&self, skewed: bool, seen: Option<Span>) -> Result<()> {
        match seen {
            Some(at) if skewed => Err(reads_restored_cursor(at, self.name)),
            _ => Ok(()),
        }
    }

    /// The state after statement `s` at `path`, entered with `skewed`. Its nested lists number
    /// as `allocate::Scope::region` numbers them, which is how the plan's restores name them.
    fn stmt(
        &self,
        s: &V2Stmt,
        path: &mut Path,
        targets: &mut Vec<Target<Option<bool>>>,
        skewed: bool,
    ) -> Result<Option<bool>> {
        let inside = self.restores_inside(path);
        match s {
            V2Stmt::Break { label, .. } | V2Stmt::Continue { label, .. } => {
                let is_continue = matches!(s, V2Stmt::Continue { .. });
                match jump_target(targets, label.as_deref(), is_continue) {
                    Some(i) => {
                        let t = &mut targets[i];
                        let slot = if is_continue { &mut t.cont } else { &mut t.brk };
                        *slot = join_skew(*slot, Some(skewed));
                    }
                    None => self.leave(skewed, self.after.escape)?,
                }
                Ok(None)
            }
            V2Stmt::Return { .. } | V2Stmt::ReturnError { .. } => {
                self.leaf(s, skewed)?;
                self.leave(skewed, self.after.exit)?;
                Ok(None)
            }
            _ if !skewed && !inside => Ok(Some(false)),
            V2Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                let at = self.head(s, Some(cond), skewed)?;
                self.arms(&[then_body, else_body], path, targets, at, false)
            }
            V2Stmt::IfLetSome {
                init,
                then_body,
                else_body,
                ..
            } => {
                let at = self.head(s, Some(init), skewed)?;
                self.arms(&[then_body, else_body], path, targets, at, false)
            }
            V2Stmt::Match {
                scrutinee, arms, ..
            } => {
                let at = self.head(s, Some(scrutinee), skewed)?;
                let lists: Vec<&Vec<V2Stmt>> = arms.iter().map(|a| &a.body).collect();
                let skips = !arms
                    .iter()
                    .any(|a| matches!(a.pattern, crate::v2::ast::MatchPattern::Wildcard(_)));
                self.arms(&lists, path, targets, at, skips)
            }
            V2Stmt::LetSome {
                init, else_body, ..
            } => {
                let at = self.head(s, Some(init), skewed)?;
                // The `else` diverges: what follows runs after the head.
                self.arms(&[else_body], path, targets, at, true)
            }
            V2Stmt::Block { label, body, .. } => {
                targets.push(Target {
                    label: (!label.is_empty()).then(|| label.clone()),
                    is_loop: false,
                    brk: None,
                    cont: None,
                });
                path.push(0);
                let out = self.list(body, path, targets, Some(skewed));
                path.pop();
                let t = targets.pop().expect("the block's own target");
                Ok(join_skew(out?, t.brk))
            }
            V2Stmt::While {
                cond,
                body,
                label,
                cancel_on_abort: false,
                ..
            } => self.repeat(s, Some(cond), label, body, path, targets, skewed),
            V2Stmt::ForEach {
                iter: crate::v2::ast::ForEachIter::Range { .. },
                body,
                label,
                cancel_on_abort: false,
                else_body: None,
                ..
            } => self.repeat(s, None, label, body, path, targets, skewed),
            _ => self.leaf(s, skewed),
        }
    }

    /// The state after one of `lists` (or none, when `skips`) entered with `at` (`None`: the
    /// head left).
    fn arms(
        &self,
        lists: &[&Vec<V2Stmt>],
        path: &mut Path,
        targets: &mut Vec<Target<Option<bool>>>,
        at: Option<bool>,
        skips: bool,
    ) -> Result<Option<bool>> {
        let Some(at) = at else { return Ok(None) };
        let mut out = skips.then_some(at);
        for (i, l) in lists.iter().enumerate() {
            path.push(i);
            let st = self.list(l, path, targets, Some(at));
            path.pop();
            out = join_skew(out, st?);
        }
        Ok(out)
    }

    /// The state after a loop `s` whose head (`cond`, or a range's test) runs before each pass
    /// of `body`.
    #[allow(clippy::too_many_arguments)]
    fn repeat(
        &self,
        s: &V2Stmt,
        cond: Option<&V2Expr>,
        label: &Option<String>,
        body: &[V2Stmt],
        path: &mut Path,
        targets: &mut Vec<Target<Option<bool>>>,
        skewed: bool,
    ) -> Result<Option<bool>> {
        let mut entry = skewed;
        loop {
            let Some(at) = self.head(s, cond, entry)? else {
                return Ok(None);
            };
            targets.push(Target {
                label: label.clone(),
                is_loop: true,
                brk: None,
                cont: None,
            });
            path.push(0);
            let out = self.list(body, path, targets, Some(at));
            path.pop();
            let t = targets.pop().expect("the loop's own target");
            // The head runs again from the end of the body and from each `continue`.
            let back = join_skew(out?, t.cont);
            let next = skewed || back.unwrap_or(false);
            if next == entry {
                return Ok(join_skew(Some(at), t.brk));
            }
            entry = next;
        }
    }

    /// The state after the head of `s` (its statement lists cleared), whose value is `head`.
    fn head(&self, s: &V2Stmt, head: Option<&V2Expr>, skewed: bool) -> Result<Option<bool>> {
        let mut shell = s.clone();
        for b in blocks_mut(&mut shell) {
            b.clear();
        }
        self.leaf(&shell, skewed)?;
        Ok(Some(
            skewed && !head.is_some_and(|e| surely_reads(e, self.name)),
        ))
    }

    /// The state after statement `s`, which the walk does not look into.
    fn leaf(&self, s: &V2Stmt, skewed: bool) -> Result<Option<bool>> {
        if !skewed {
            return Ok(Some(false));
        }
        if observes_cursor(s) {
            return Err(reads_restored_cursor(stmt_span(s), self.name));
        }
        // A `?`, or a diverging branch of a value, leaves before the rest of `s`.
        if leaves_early(s) {
            self.leave(true, self.after.escape.or(self.after.exit))?;
        }
        Ok(Some(!match s {
            // `o = E;` / `stack_obj = E;`: the cursor holds `E` in both.
            V2Stmt::Assign {
                target: V2Expr::Ident(_, n),
                op: V2AssignOp::Set,
                ..
            } if n == self.name || n == CURSOR => true,
            V2Stmt::Assign { target, value, .. } => {
                surely_reads(target, self.name) || surely_reads(value, self.name)
            }
            V2Stmt::Expr { expr, .. } => surely_reads(expr, self.name),
            V2Stmt::Let { init, .. } => surely_reads(init, self.name),
            _ => false,
        }))
    }
}

/// `a` and `b` joined: the fact may hold where it may on either path that reaches.
fn join_skew(a: Option<bool>, b: Option<bool>) -> Option<bool> {
    match (a, b) {
        (None, x) | (x, None) => x,
        (Some(x), Some(y)) => Some(x || y),
    }
}

/// The error for an observation of the cursor where a restore for handle `name` may have put
/// the handle's object in place of the one the source left there.
fn reads_restored_cursor(span: Span, name: &str) -> Error {
    Error::at(
        span,
        format!(
            "this statement may observe the cursor ('stack_obj', a call, whose frame starts with it, raw code, or a guard's glue) where the source last moved it, but the compiler has already put it back to '{name}' for a use that has not run there (later, or on another path): use '{name}' on every path first, or move the cursor again ('stack_obj = ..;')"
        ),
    )
}

/// Whether evaluating `e` reads `name` on every path: outside a short-circuit operand, a closure
/// and any call's arguments (a builtin may evaluate one only on some paths, as
/// `unwrap_or_else` does), or in every arm of a branch.
fn surely_reads(e: &V2Expr, name: &str) -> bool {
    match e {
        V2Expr::Ident(_, n) => n == name,
        V2Expr::Field { base: inner, .. }
        | V2Expr::Deref { inner, .. }
        | V2Expr::Unary { inner, .. }
        | V2Expr::Unsafe { inner, .. }
        | V2Expr::Try { inner, .. } => surely_reads(inner, name),
        V2Expr::Index { base, index, .. } => surely_reads(base, name) || surely_reads(index, name),
        V2Expr::Binary { lhs, op, rhs, .. } => {
            surely_reads(lhs, name)
                || (!matches!(op, V2BinOp::And | V2BinOp::Or) && surely_reads(rhs, name))
        }
        V2Expr::Tuple(_, items) | V2Expr::Array(_, items) => {
            items.iter().any(|x| surely_reads(x, name))
        }
        V2Expr::If {
            cond,
            then_value,
            else_value,
            ..
        } => {
            surely_reads(cond, name)
                || (surely_reads(then_value, name) && surely_reads(else_value, name))
        }
        V2Expr::Match {
            scrutinee, arms, ..
        } => surely_reads(scrutinee, name) || arms.iter().all(|a| surely_reads(&a.value, name)),
        _ => false,
    }
}

/// The statements of `list` (nested lists, closure bodies and diverging blocks included), each
/// passed to `f` once with each of its expressions (nested ones included), linear in the size of
/// `list`. [`walk_stmts`] reaches the closure bodies and diverging blocks of some positions
/// through [`stmt_blocks`](crate::v2::analysis::ast_walk::stmt_blocks) as well as through the
/// expression that holds them, so a statement already seen is skipped (a chain of nested
/// diverging `let x = if ..` would otherwise be walked once per enclosing walk).
fn each_expr<'a>(list: &'a [V2Stmt], f: &mut dyn FnMut(&'a V2Stmt, &'a V2Expr)) {
    fn go<'a>(
        list: &'a [V2Stmt],
        seen: &mut BTreeSet<*const V2Stmt>,
        f: &mut dyn FnMut(&'a V2Stmt, &'a V2Expr),
    ) {
        walk_stmts(list, &mut |st| {
            if !seen.insert(std::ptr::from_ref(st)) {
                return;
            }
            for e in stmt_exprs(st) {
                walk_expr(e, &mut |x| {
                    f(st, x);
                    if let V2Expr::Closure { body, .. } | V2Expr::Block { body, .. } = x {
                        go(body, seen, f);
                    }
                });
            }
        });
    }
    go(list, &mut BTreeSet::new(), f);
}

/// Whether `s` (nested statements, closures and raw code included) may observe the cursor: it
/// names `stack_obj` other than as the target of `stack_obj = E;`, it calls anything (a tree's
/// frame starts with its caller's cursor; a builtin may read it), or it holds raw code (which
/// may read it through any operand, or branch).
pub(super) fn observes_cursor(s: &V2Stmt) -> bool {
    let list = std::slice::from_ref(s);
    let mut found = false;
    walk_stmts(list, &mut |st| found |= matches!(st, V2Stmt::RawAir { .. }));
    each_expr(list, &mut |st, x| {
        let moved = matches!(
            st,
            V2Stmt::Assign { target, op: V2AssignOp::Set, .. } if std::ptr::eq(target, x)
        );
        found |= matches!(x, V2Expr::Call { .. } | V2Expr::MethodCall { .. })
            || (is_ident(x, CURSOR) && !moved);
    });
    found
}

/// Whether the glue of guard `s` may observe the cursor: an `on_drop` body that does, or a
/// `try_lock` place or holder read through it.
pub(super) fn guard_glue_observes(s: &V2Stmt) -> bool {
    let mut shell = s.clone();
    if let V2Stmt::Guard { body, .. } = &mut shell {
        body.clear();
    }
    observes_cursor(&shell)
}

/// Whether `s` may leave before its end through a `?` or a diverging branch of a value.
fn leaves_early(s: &V2Stmt) -> bool {
    let mut found = false;
    each_expr(std::slice::from_ref(s), &mut |_, x| {
        found |= matches!(x, V2Expr::Try { .. } | V2Expr::Block { .. });
    });
    found
}

/// The `break` / `continue` statements in `s` (itself included) that leave it: to a loop or
/// block around it.
pub(super) fn jumps_out(s: &V2Stmt) -> Vec<Exit> {
    fn walk(list: &[V2Stmt], loops: usize, labels: &mut Vec<String>, out: &mut Vec<Exit>) {
        for s in list {
            match s {
                V2Stmt::Break { label, .. } | V2Stmt::Continue { label, .. } => {
                    let caught = match label {
                        Some(l) => labels.contains(l),
                        None => loops > 0,
                    };
                    if !caught {
                        out.push(Exit {
                            label: label.clone(),
                            is_continue: matches!(s, V2Stmt::Continue { .. }),
                        });
                    }
                }
                V2Stmt::While { label, body, .. }
                | V2Stmt::ForEach {
                    label,
                    body,
                    else_body: None,
                    ..
                } => {
                    labels.extend(label.clone());
                    walk(body, loops + 1, labels, out);
                    if label.is_some() {
                        labels.pop();
                    }
                }
                // A `for .. else`'s `else` runs after the loop: taken as outside it.
                V2Stmt::ForEach {
                    label,
                    body,
                    else_body: Some(e),
                    ..
                } => {
                    labels.extend(label.clone());
                    walk(body, loops + 1, labels, out);
                    if label.is_some() {
                        labels.pop();
                    }
                    walk(e, loops, labels, out);
                }
                V2Stmt::Block { label, body, .. } if !label.is_empty() => {
                    labels.push(label.clone());
                    walk(body, loops, labels, out);
                    labels.pop();
                }
                _ => {
                    for b in crate::v2::analysis::ast_walk::stmt_blocks(s) {
                        walk(b, loops, labels, out);
                    }
                }
            }
        }
    }
    let mut out = Vec::new();
    walk(std::slice::from_ref(s), 0, &mut Vec::new(), &mut out);
    out
}
