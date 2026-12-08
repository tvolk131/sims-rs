//! `stack_obj` clobbers, redundant bool returns, negated comparisons, collapsible chains and raw bare calls.

use super::*;

impl FileLinter<'_> {
    /// Reports the first `self` after `stack_obj` is reassigned, once per reassignment.
    /// Returns whether `list` ends the clobbered state (a `stack_obj = self` restore, or a
    /// report) anywhere, and the state where control leaves `list` (its end, or a statement
    /// that always leaves it).
    pub(super) fn clobber_walk(
        &mut self,
        list: &[V2Stmt],
        clobbered: Option<Span>,
    ) -> (bool, Option<Span>) {
        // A `let` in this list (or in the scope of a guard in it, which runs on to the list's
        // end) ends with it: a shadowing binding's handle state does not leak out
        // (stores to outer bindings do).
        let declared: BTreeSet<String> = guard_scope(list)
            .filter(|s| {
                matches!(
                    s,
                    V2Stmt::Let { .. } | V2Stmt::LetSome { .. } | V2Stmt::LetUninit { .. }
                )
            })
            .flat_map(V2Stmt::binding_names)
            .cloned()
            .collect();
        let outer: BTreeSet<String> = declared
            .iter()
            .filter(|n| self.self_handles.contains(*n))
            .cloned()
            .collect();
        // Control goes on past a list that always leaves by `return` (no jump out of it) only
        // by a raw jump: its handle stores do not reach what follows it.
        let leaves = !self.raw_edges && list.iter().any(stmt_leaves) && !jumps_out(list);
        let before = leaves.then(|| self.self_handles.clone());
        let walked = self.clobber_walk_list(list, clobbered);
        for name in declared {
            if outer.contains(&name) {
                self.self_handles.insert(name);
            } else {
                self.self_handles.remove(&name);
            }
        }
        if let Some(before) = before {
            self.self_handles = before;
        }
        walked
    }

    fn clobber_walk_list(
        &mut self,
        list: &[V2Stmt],
        mut clobbered: Option<Span>,
    ) -> (bool, Option<Span>) {
        let finds_best = |e: &V2Expr| {
            expr_any(
                e,
                &mut |x| matches!(x, V2Expr::Call { callee, .. } if is_ident(callee, "find_best_interaction")),
            )
        };
        let mut ended = false;
        // The cleanups pending past this list's own are an enclosing list's: a release or a
        // shadowing `let` here touches them on this path alone, so they are put back after it.
        let base = self.clobber_cleanups.len();
        let outer = self.clobber_cleanups.clone();
        // Whether the state where control leaves the list is `clobbered`: it is at the list's
        // end, or at a jump statement in it that leaves. A compound statement that leaves (an
        // `if` whose branches return, an endless loop) leaves it in states not told apart.
        let mut exit_known = !self.raw_edges;
        // A guard's scope is the rest of its block, nested in it (an `if let` lock's is its
        // `then` block): the walk goes on into it as into the rest of `list`.
        let mut list = list;
        let mut next = 0;
        while let Some(s) = list.get(next) {
            let i = next;
            next += 1;
            if let V2Stmt::Guard {
                name,
                init: GuardInit::OnDrop { body: glue },
                body,
                ..
            } = s
            {
                // The closure runs when control leaves this list, after what follows, unless
                // every path releases it first.
                self.clobber_cleanups.push(PendingCleanup {
                    name: name.clone(),
                    glue: glue.clone(),
                    frozen: BTreeMap::new(),
                    released: releases_on_every_path(body, name),
                });
                list = body;
                next = 0;
                continue;
            }
            if let V2Stmt::Release { name, defuse, .. } = s
                && let Some(at) = self
                    .clobber_cleanups
                    .iter()
                    .rposition(|c| !c.released && c.name == *name)
            {
                // `drop(g)` runs the closure now; `g.defuse()` forgets it. Written in a nested
                // block, the rest of its path leaves the tree.
                self.clobber_cleanups[at].released = true;
                if !defuse {
                    let cleanup = self.clobber_cleanups[at].clone();
                    let (glue_ended, out) = self.clobber_walk_cleanup(&cleanup, clobbered);
                    ended |= glue_ended;
                    clobbered = out;
                }
                continue;
            }
            // A `let` naming what a pending closure names hides it from here on: the closure
            // still sees the binding it was written with, as it stands now.
            if matches!(
                s,
                V2Stmt::Let { .. } | V2Stmt::LetSome { .. } | V2Stmt::LetUninit { .. }
            ) {
                for name in s.binding_names() {
                    let held = self.self_handles.contains(name);
                    for c in &mut self.clobber_cleanups {
                        c.frozen.entry(name.clone()).or_insert(held);
                    }
                }
            }
            // A local that takes this object's handle before any reassignment holds it
            // (`let saved = stack_obj;`), and assigning it back restores `self`.
            let handle = |e: &V2Expr| is_ident(e, "stack_obj") || is_ident(e, "self");
            match s {
                V2Stmt::Let {
                    name,
                    tuple: None,
                    init,
                    ..
                } => {
                    if clobbered.is_none() && handle(init) {
                        self.self_handles.insert(name.clone());
                    } else {
                        self.self_handles.remove(name);
                    }
                }
                V2Stmt::Let { tuple: Some(_), .. } => {
                    for name in s.binding_names() {
                        self.self_handles.remove(name);
                    }
                }
                V2Stmt::Assign {
                    target: V2Expr::Ident(_, name),
                    value,
                    ..
                } if name != "stack_obj" => {
                    if clobbered.is_none() && handle(value) {
                        self.self_handles.insert(name.clone());
                    } else {
                        self.self_handles.remove(name);
                    }
                }
                _ => {}
            }
            let is_clobber = match s {
                V2Stmt::Assign {
                    target,
                    op: V2AssignOp::Set,
                    value,
                    ..
                } if is_ident(target, "stack_obj") => {
                    let restores = is_ident(value, "self")
                        || matches!(value, V2Expr::Ident(_, n) if self.self_handles.contains(n));
                    if restores {
                        clobbered = None;
                        ended = true;
                        continue;
                    }
                    // `stack_obj = stack_obj;` changes nothing.
                    !is_ident(value, "stack_obj")
                }
                // `find_best_interaction()` leaves its pick in `stack_obj`.
                other => {
                    !self.symbols.user_defined("find_best_interaction")
                        && stmt_exprs(other).into_iter().any(finds_best)
                }
            };
            if let Some(at) = clobbered
                && let Some(use_at) = stmt_exprs(s)
                    .into_iter()
                    .find_map(|e| mentions_ident(e, "self"))
            {
                self.report_clobber(use_at, at);
                clobbered = None;
                ended = true;
            }
            if is_clobber {
                clobbered = Some(stmt_span(s));
            }
            let mut inner_ended = false;
            if let V2Stmt::Guard {
                init:
                    GuardInit::TryLock {
                        on_locked: on_locked @ (OnLocked::Else(_) | OnLocked::Try),
                        ..
                    },
                body,
                ..
            } = s
            {
                // `let Some(g) = m.try_lock() else { alt };` / `m.try_lock()?`: `alt` leaves,
                // and the guard's scope goes on as the rest of the list.
                if let Some(alt) = on_locked.body() {
                    inner_ended |= self.clobber_walk(alt, clobbered).0;
                }
                if inner_ended {
                    clobbered = None;
                    ended = true;
                }
                list = body;
                next = 0;
                continue;
            }
            if let V2Stmt::IfLetSome {
                then_body,
                else_body,
                ..
            } = s
            {
                // `if let Some(x)` binds a new `x` in its `then` block alone: an outer `x`
                // holding this object's handle is hidden there, and back after it.
                let held = s
                    .binding_names()
                    .filter(|name| self.self_handles.remove(*name))
                    .collect::<Vec<_>>();
                inner_ended |= self.clobber_walk(then_body, clobbered).0;
                for name in s.binding_names() {
                    self.self_handles.remove(name);
                }
                self.self_handles.extend(held.into_iter().cloned());
                inner_ended |= self.clobber_walk(else_body, clobbered).0;
            } else if let V2Stmt::Block { label, body, .. } = s {
                // A block's body runs from its start. When control leaves it only by falling
                // off its end (or a last `break 'b;`), the state there goes on past the
                // block. Otherwise the paths past it are not told apart: as for an `if`, a
                // restore or report anywhere in it ends the state, and else it stands. A
                // guard's scope runs on to the block's end, so its statements are the
                // block's (an `on_drop` closure's jumps stay in the closure).
                let scope: Vec<&V2Stmt> = guard_scope(body).collect();
                let own_break = matches!(scope.last(),
                    Some(V2Stmt::Break { label: Some(l), .. }) if l == label);
                let run = &scope[..scope.len() - usize::from(own_break)];
                let straight = !self.raw_edges
                    && run.iter().all(|s| match s {
                        V2Stmt::Guard {
                            init: GuardInit::OnDrop { .. },
                            ..
                        } => true,
                        // The `else` of a lock that goes on into its scope always leaves:
                        // like `if c { return; }`, only a jump to the block counts.
                        V2Stmt::Guard {
                            init: GuardInit::TryLock { on_locked, .. },
                            ..
                        } if scope_goes_on(s) => {
                            !on_locked.body().is_some_and(|alt| jumps_to(alt, label))
                        }
                        _ => !jumps_to(std::slice::from_ref(*s), label) && !stmt_leaves(s),
                    });
                let (body_ended, out) = self.clobber_walk(body, clobbered);
                if straight {
                    ended |= body_ended;
                    clobbered = out;
                } else {
                    inner_ended |= body_ended;
                }
            } else {
                for b in stmt_blocks(s) {
                    inner_ended |= self.clobber_walk(b, clobbered).0;
                }
            }
            if matches!(s, V2Stmt::LetSome { tuple: Some(_), .. }) {
                for name in s.binding_names() {
                    self.self_handles.remove(name);
                }
            }
            if inner_ended {
                clobbered = None;
                ended = true;
            }
            // An endless loop may never end the list (it has no cleanups to run then).
            if matches!(
                s,
                V2Stmt::While {
                    cond: V2Expr::Bool(_, true),
                    ..
                }
            ) {
                exit_known = false;
            }
            // What follows a statement that always leaves runs only by a raw jump.
            if ends_list(list, i, self.raw_edges) {
                exit_known &= matches!(
                    s,
                    V2Stmt::Return { .. }
                        | V2Stmt::ReturnError { .. }
                        | V2Stmt::Break { .. }
                        | V2Stmt::Continue { .. }
                );
                break;
            }
        }
        // Cleanups run last first, in the state where control leaves the list, and each
        // leaves its own state to the next. Where that state is not known, each is checked
        // from an unclobbered start: what it clobbers itself still counts.
        let own: Vec<PendingCleanup> = self
            .clobber_cleanups
            .drain(base..)
            .filter(|c| !c.released)
            .collect();
        self.clobber_cleanups = outer;
        if !own.is_empty() && !exit_known {
            clobbered = None;
        }
        for cleanup in own.iter().rev() {
            let (glue_ended, out) = self.clobber_walk_cleanup(cleanup, clobbered);
            ended |= glue_ended;
            // The cleanups may never run, or run from states not told apart: each is checked
            // alone, and none hands its state on.
            if exit_known {
                clobbered = out;
            }
        }
        (ended, clobbered)
    }

    /// Walks `cleanup`'s closure from `clobbered`, each name a later `let` hid holding the
    /// handle it held then.
    fn clobber_walk_cleanup(
        &mut self,
        cleanup: &PendingCleanup,
        clobbered: Option<Span>,
    ) -> (bool, Option<Span>) {
        let now: Vec<(String, bool)> = cleanup
            .frozen
            .iter()
            .map(|(name, held)| {
                let current = self.self_handles.contains(name);
                if *held {
                    self.self_handles.insert(name.clone());
                } else {
                    self.self_handles.remove(name);
                }
                (name.clone(), current)
            })
            .collect();
        let walked = self.clobber_walk(&cleanup.glue, clobbered);
        for (name, held) in now {
            if held {
                self.self_handles.insert(name);
            } else {
                self.self_handles.remove(&name);
            }
        }
        walked
    }

    fn report_clobber(&mut self, use_at: Span, clobber_at: Span) {
        self.warn(
            STACK_OBJ_CLOBBER_AFTER_SELF,
            use_at,
            format!(
                "`self` here is the object `stack_obj` was set to on line {}, not this object",
                clobber_at.line
            ),
            Some("in a Sim-context body `self` follows `stack_obj`. To act on the other object, write `stack_obj.<field>` (`stack_obj.attr[N]` for a state) — it compiles to the same operand and says so; to act on this object, restore it first with `stack_obj = self;` (or a handle saved before the swap)".to_owned()));
    }

    pub(super) fn redundant_bool_return(&mut self, list: &[V2Stmt], i: usize) {
        let ret_bool = |s: &[V2Stmt]| match s {
            [
                V2Stmt::Return {
                    value: Some(V2Expr::Bool(_, b)),
                    ..
                },
            ] => Some(*b),
            _ => None,
        };
        let V2Stmt::If {
            span,
            cond,
            then_body,
            else_body,
        } = &list[i]
        else {
            return;
        };
        let Some(t) = ret_bool(then_body) else {
            return;
        };
        let other = if else_body.is_empty() {
            list.get(i + 1)
                .and_then(|n| ret_bool(std::slice::from_ref(n)))
        } else {
            ret_bool(else_body)
        };
        // Only the same-polarity form: `return c;` ends on the node that tests `c`, with
        // the same exits, so the tree's last result is unchanged. The inverted form
        // (`if c { return false; } return true;`) would need `return !c;`, which ends
        // on the opposite last result, observable at the tree's exit.
        if !t || other != Some(false) {
            return;
        }
        // The `if` lowers to the node testing `c` only when `c` cannot fold: a constant
        // comparison (`1 < 2`) folds away, leaving the node before it as the last
        // result, where `return 1 < 2;` would run a compare. A literal or `&&` / `||`
        // with one may fold in part. Each comparison must read a place or call.
        // An `on_drop` closure runs before each `return`, so the two forms lower
        // differently.
        // Only one test, or `a && b` of two: a longer chain lowers `return` through a
        // local. Inside a block (`animate`, a guard's scope) `return` leaves through the
        // block's exit, after the test.
        if may_fold(cond) || self.body_has_glue || self.in_block > 0 || !one_or_two_tests(cond) {
            return;
        }
        let suggestion = print_expr(cond).map(|c| format!("return {c};"));
        let fix = self.redundant_bool_return_fix(*span, else_body.is_empty(), list.get(i + 1));
        self.emit_with_fix(
            REDUNDANT_BOOL_RETURN,
            *span,
            "this `if` returns true when the condition holds and false otherwise".to_owned(),
            Some("return the condition directly: `return <condition>;`".to_owned()),
            suggestion,
            Some(
                "`if c { return false; } return true;` is not reported: `return !c;` ends the \
                 tree on the opposite last result"
                    .to_owned(),
            ),
            fix,
        );
    }

    /// Exact byte edit turning `if <cond> { return true; } [else { return false; } | return false;]`
    /// into `return <cond>;`, skipped when preceded by `else` or when any replaced range holds a comment.
    fn redundant_bool_return_fix(
        &self,
        if_span: Span,
        no_else: bool,
        next_stmt: Option<&V2Stmt>,
    ) -> Option<LintFix> {
        let toks = self.tokens;
        let if_idx = self.token_at(if_span)?;
        if !is_kw(toks.get(if_idx), "if") {
            return None;
        }
        // `else if c { return true; } else { return false; }` cannot become `else return c;`.
        if if_idx > 0 && is_kw(toks.get(if_idx - 1), "else") {
            return None;
        }
        let mut depth = 0i32;
        let mut open_idx = None;
        for (k, t) in toks.iter().enumerate().skip(if_idx + 1) {
            match t.kind {
                TokenKind::LParen | TokenKind::LBracket => depth += 1,
                TokenKind::RParen | TokenKind::RBracket => depth -= 1,
                TokenKind::LBrace if depth == 0 => {
                    open_idx = Some(k);
                    break;
                }
                TokenKind::RBrace | TokenKind::Semicolon | TokenKind::Eof => return None,
                _ => {}
            }
        }
        let open_idx = open_idx?;
        if open_idx <= if_idx + 1 {
            return None;
        }
        let close_idx = *self.brace_pairs.get(&open_idx)?;
        let if_start = self.offset(toks[if_idx].span)?;
        let cond_start = self.offset(toks[if_idx + 1].span)?;
        let open_off = self.offset(toks[open_idx].span)?;
        let cond_src = self.source.get(cond_start..open_off)?.trim();
        if cond_src.is_empty() {
            return None;
        }
        let end_off = if no_else {
            let V2Stmt::Return { span: ret_span, .. } = next_stmt? else {
                return None;
            };
            let ret_idx = self.token_at(*ret_span)?;
            if ret_idx != close_idx + 1 {
                return None;
            }
            let mut semi_idx = None;
            for (k, t) in toks.iter().enumerate().skip(ret_idx + 1) {
                match t.kind {
                    TokenKind::Semicolon => {
                        semi_idx = Some(k);
                        break;
                    }
                    TokenKind::LBrace | TokenKind::RBrace | TokenKind::Eof => return None,
                    _ => {}
                }
            }
            let semi_off = self.offset(toks[semi_idx?].span)?;
            if self.source.get(semi_off..=semi_off) != Some(";") {
                return None;
            }
            semi_off + 1
        } else {
            if !is_kw(toks.get(close_idx + 1), "else")
                || toks.get(close_idx + 2).map(|t| &t.kind) != Some(&TokenKind::LBrace)
            {
                return None;
            }
            let else_close = *self.brace_pairs.get(&(close_idx + 2))?;
            let close_off = self.offset(toks[else_close].span)?;
            if self.source.get(close_off..=close_off) != Some("}") {
                return None;
            }
            close_off + 1
        };
        if if_start >= end_off || self.source.get(if_start..end_off).is_none_or(has_comment) {
            return None;
        }
        Some(LintFix {
            edits: vec![TextEdit {
                start: if_start,
                end: end_off,
                replacement: format!("return {cond_src};"),
            }],
            imports: Vec::new(),
            applicability: Applicability::MachineApplicable,
        })
    }

    /// Whether lowering found the negated compare `!(inner)` at `span` quiet
    /// ([`ExpandedV2Object::quiet_negations`], keyed by the text of the expression it
    /// lowered): a `#[temp(k)]` binding's name there is its register `temp[k]`, as the desugar
    /// hands it to lowering.
    ///
    /// [`ExpandedV2Object::quiet_negations`]: sims_antics::v2::lower::ExpandedV2Object
    fn lowered_quiet(&self, span: Span, inner: &V2Expr) -> bool {
        let mut bound: Vec<(String, u8)> = Vec::new();
        walk_expr(inner, &mut |x| {
            if let V2Expr::Ident(at, n) = x
                && let Some(&k) = self.temp_places.get(&(at.line, at.column))
                && !bound.iter().any(|(b, _)| b == n)
            {
                bound.push((n.clone(), k));
            }
        });
        let lowered = sims_antics::v2::temp_bindings::as_registers(inner, &bound);
        print_expr(&lowered).is_some_and(|text| {
            self.quiet_negations
                .contains(&(span.line, span.column, text))
        })
    }

    /// `negated_comparison`: an `if` / `while` testing `!(a op b)` whose both successors
    /// overwrite the last result before anything reads it, so the flipped compare's opposite
    /// result is never observed: each runs a plain store first ([`runs_a_quiet_node`]), or
    /// lowering proved it ([`ExpandedV2Object::quiet_negations`]: a store, a test, a `break` /
    /// `continue` or the code after the block that does, in every copy lowered).
    ///
    /// [`ExpandedV2Object::quiet_negations`]: sims_antics::v2::lower::ExpandedV2Object
    pub(super) fn negated_comparison(&mut self, list: &[V2Stmt], i: usize) {
        let next = list.get(i + 1);
        let (cond, on_true, on_false) = match &list[i] {
            V2Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            } => (cond, then_body.first().or(next), else_body.first().or(next)),
            // An empty body loops back to the test, which is a node.
            V2Stmt::While { cond, body, .. } => (cond, body.first().or(Some(&list[i])), next),
            _ => return,
        };
        if let (
            V2Stmt::If { .. },
            V2Expr::Binary {
                op: V2BinOp::And | V2BinOp::Or,
                ..
            },
        ) = (&list[i], cond)
        {
            self.negated_chain_leaves(cond);
            return;
        }
        // An `unsafe { }` block builds what its statements build.
        let (on_true, on_false) = (unsafe_first(on_true), unsafe_first(on_false));
        let V2Expr::Unary {
            span,
            op: V2UnaryOp::Not,
            inner,
        } = cond
        else {
            return;
        };
        let V2Expr::Binary { lhs, op, rhs, .. } = inner.as_ref() else {
            return;
        };
        let Some(flip) = flipped(*op) else {
            return;
        };
        let sim = self.sim_body;
        let (states, consts, enums) = (&self.states, &self.consts, &self.enum_value_heads);
        let temps = &self.temp_places;
        let quiet = |s: Option<&V2Stmt>| {
            s.is_some_and(|s| {
                runs_a_quiet_node(
                    s,
                    sim,
                    &|f| states.contains_key(f),
                    &|n| consts.contains(n),
                    &|e| enums.contains(e),
                    &|at| temps.contains_key(&(at.line, at.column)),
                )
            })
        };
        let lowered = || self.lowered_quiet(*span, inner);
        if !(quiet(on_true) && quiet(on_false) || lowered()) {
            return;
        }
        let operand = |e: &V2Expr| {
            print_expr(e).map(|t| {
                if matches!(e, V2Expr::Binary { .. } | V2Expr::If { .. }) {
                    format!("({t})")
                } else {
                    t
                }
            })
        };
        let (Some(op_s), Some(flip_s)) = (binop_str(*op), binop_str(flip)) else {
            return;
        };
        let suggestion = operand(lhs)
            .zip(operand(rhs))
            .map(|(l, r)| format!("{l} {flip_s} {r}"));
        let fix = self.token_at(*span).and_then(|bang_idx| {
            let (edit, close) = find_negated_comparison_edit(
                self.source,
                self.tokens,
                &|s| self.offset(s),
                bang_idx,
                self.tokens.len(),
            )?;
            // Must be the whole condition right before `{`.
            (self.tokens.get(close + 1).map(|t| &t.kind) == Some(&TokenKind::LBrace)).then(|| {
                LintFix {
                    edits: vec![edit],
                    imports: Vec::new(),
                    applicability: Applicability::MachineApplicable,
                }
            })
        });
        self.emit_with_fix(
            NEGATED_COMPARISON,
            *span,
            format!("`!(a {op_s} b)` is `a {flip_s} b`"),
            Some(format!("write the comparison with `{flip_s}`")),
            suggestion,
            Some("v2 keeps `!(a op b)` as the negated compare node with its branches swapped (the opposite last-result polarity); this one is only reported because both branches go on to a node that overwrites the last result without reading it or faulting (a plain store or test, directly or past a `break`, `continue` or the block's end), so the node's own result is never observed. Before a call, a primitive, `sleep` or the tree's end the result is observable, and that is not reported. If you mirror an original tree's node bytes on purpose, allow this lint".to_owned()),
            fix,
        );
    }

    /// `negated_comparison` on the leaves of an `if a || b ..` / `if a && b ..` chain: a leaf
    /// `!(x op y)` lowering found quiet ([`ExpandedV2Object::quiet_negations`]: each exit, the
    /// next leaf's test or an arm, overwrites the last result before anything reads it).
    ///
    /// [`ExpandedV2Object::quiet_negations`]: sims_antics::v2::lower::ExpandedV2Object
    fn negated_chain_leaves(&mut self, cond: &V2Expr) {
        let V2Expr::Binary { op, .. } = cond else {
            return;
        };
        let mut leaves = Vec::new();
        chain_leaves(cond, *op, &mut leaves);
        for leaf in leaves {
            let V2Expr::Unary {
                span,
                op: V2UnaryOp::Not,
                inner,
            } = leaf
            else {
                continue;
            };
            let V2Expr::Binary { lhs, op, rhs, .. } = inner.as_ref() else {
                continue;
            };
            let Some(flip) = flipped(*op) else {
                continue;
            };
            let quiet = self.lowered_quiet(*span, inner);
            let (Some(op_s), Some(flip_s)) = (binop_str(*op), binop_str(flip)) else {
                continue;
            };
            if !quiet {
                continue;
            }
            let operand = |e: &V2Expr| {
                print_expr(e).map(|t| {
                    if matches!(e, V2Expr::Binary { .. } | V2Expr::If { .. }) {
                        format!("({t})")
                    } else {
                        t
                    }
                })
            };
            let suggestion = operand(lhs)
                .zip(operand(rhs))
                .map(|(l, r)| format!("{l} {flip_s} {r}"));
            let fix = self.token_at(*span).and_then(|bang_idx| {
                let (edit, close) = find_negated_comparison_edit(
                    self.source,
                    self.tokens,
                    &|s| self.offset(s),
                    bang_idx,
                    self.tokens.len(),
                )?;
                // A leaf of the chain: `||` / `&&` or the body's `{` follows.
                matches!(
                    self.tokens.get(close + 1).map(|t| &t.kind),
                    Some(TokenKind::LBrace | TokenKind::OrOr | TokenKind::AndAnd)
                )
                .then(|| LintFix {
                    edits: vec![edit],
                    imports: Vec::new(),
                    applicability: Applicability::MachineApplicable,
                })
            });
            self.emit_with_fix(
                NEGATED_COMPARISON,
                *span,
                format!("`!(a {op_s} b)` is `a {flip_s} b`"),
                Some(format!("write the comparison with `{flip_s}`")),
                suggestion,
                Some("v2 keeps `!(a op b)` as the negated compare node with its exits swapped (the opposite last-result polarity); in this `||` / `&&` chain lowering found that both exits, the next operand's test or a branch, overwrite the last result without reading it or faulting, so the node's own result is never observed. If you mirror an original tree's node bytes on purpose, allow this lint".to_owned()),
                fix,
            );
        }
    }

    /// `raw_bare_call_false_exit`: a `raw` block that v2 code follows, ending in a bare
    /// `call N(...);` statement, whose false edge is the tree's false exit rather than
    /// the code after the block. (Inside a block of `.air`, the false exit is visible to
    /// whoever writes `.air`; a lifted tree mirrors the original's.)
    pub(super) fn raw_bare_call(&mut self, span: Span, code: &str) {
        // Comments blanked in place, so offsets into it are offsets into `code`.
        let stripped = blank_air_comments(code);
        let Some(last) = stripped
            .split([';', '{', '}'])
            .rev()
            .find(|f| !f.trim().is_empty())
        else {
            return;
        };
        // The call must be the block's last statement: nothing (not a `}`) after its `;`.
        if !stripped.trim_end().ends_with(';') {
            return;
        }
        {
            // A label (`@done:`) may start the statement.
            let mut t = last.trim();
            while let Some(rest) = t.strip_prefix('@')
                && let Some((label, after)) = rest.split_once(':')
                && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            {
                t = after.trim_start();
            }
            // Point at the call's own line (past any label): `t` is a slice of `stripped`.
            let pos = t.as_ptr() as usize - stripped.as_ptr() as usize;
            let Some(rest) = t.strip_prefix("call") else {
                return;
            };
            // `call N(..) -> true: @a, false: @b;` names its own edges.
            if !rest.starts_with(char::is_whitespace) || rest.contains("->") {
                return;
            }
            let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
            let at = self.raw_span(span, pos);
            self.emit(
                RAW_BARE_CALL_FALSE_EXIT,
                at,
                format!("`{t};` as a statement exits the tree false when the call returns false"),
                Some(format!("to go on after either result, write `if {t} {{}}`; allow this lint if the false exit is meant")),
                None,
                Some("in `.air` a statement's false edge defaults to the tree's false exit; a v2 call statement goes on either way".to_owned()),
            );
        }
    }

    /// The source position of byte `pos` of the body of the `raw` block at `span`.
    pub(super) fn raw_span(&self, span: Span, pos: usize) -> Span {
        let Some(&body) = self.raw_bodies.get(&(span.line, span.column)) else {
            return span;
        };
        let at = body + pos;
        let line = self.line_starts.partition_point(|&s| s <= at);
        Span::new(line, at - self.line_starts[line - 1] + 1)
    }

    /// Whether a bare call to builtin `name` in the body being linted surely means the builtin:
    /// no user function the file can call takes the name, and the body is not a template's
    /// member (an object in another file that extends the template may declare one).
    pub(super) fn call_free(&self, name: &str) -> bool {
        !self.in_template && !self.user_fn(name)
    }

    /// [`Symbols::call_kind`] where the body is linted: a pure builtin's when no user
    /// function this body can call takes its name ([`Self::call_free`]), as a helper of that
    /// name in another object does not.
    pub(super) fn call_kind(&self, callee: &V2Expr) -> Option<(String, RetKind)> {
        match callee {
            V2Expr::Ident(_, n)
                if matches!(n.as_str(), "can_afford" | "expr") && self.call_free(n) =>
            {
                Some((n.clone(), RetKind::Bool))
            }
            _ => self.symbols.call_kind(callee),
        }
    }

    /// [`Self::user_fn`] for a local's reads: a `create_object` counts as a user's unless the
    /// call surely is the builtin ([`Self::call_free`]), whose `mode:` name reads nothing, and
    /// a [`REL_TRY_HELPERS`] name unless it surely is `std::rel`'s.
    pub(super) fn local_user_fn(&self, name: &str) -> bool {
        if name == "create_object" {
            !self.call_free(name)
        } else if REL_TRY_HELPERS.contains(&name) {
            // `std::rel`'s `try_daily(&mut x)` and its kin only write `x`.
            !self.std_rel_sure(name)
        } else {
            self.user_fn(name)
        }
    }
}

/// The operands of a flat `a op b op ..` chain, in evaluation order.
fn chain_leaves<'e>(expr: &'e V2Expr, op: V2BinOp, out: &mut Vec<&'e V2Expr>) {
    match expr {
        V2Expr::Binary {
            lhs, op: o, rhs, ..
        } if *o == op => {
            chain_leaves(lhs, op, out);
            chain_leaves(rhs, op, out);
        }
        other => out.push(other),
    }
}

/// `s`, or past `unsafe { }` wrappers their first statement (`None` for an empty one).
fn unsafe_first(mut s: Option<&V2Stmt>) -> Option<&V2Stmt> {
    while let Some(V2Stmt::Block {
        is_unsafe: true,
        body,
        ..
    }) = s
    {
        s = body.first();
    }
    s
}

/// An `on_drop` closure pending in `clobber_walk`: its guard's name, its body, the names a later
/// `let` hid from it with whether each held this object's handle then, and whether it was
/// released (or is on every path).
#[derive(Clone)]
pub(super) struct PendingCleanup {
    name: String,
    glue: Vec<V2Stmt>,
    frozen: BTreeMap<String, bool>,
    released: bool,
}

/// Whether guard `s`'s scope is the rest of its block (an `on_drop` guard, or a lock taken by
/// `let .. else` or `?`), not an `if let` lock's `then` block.
fn scope_goes_on(s: &V2Stmt) -> bool {
    matches!(
        s,
        V2Stmt::Guard {
            init: GuardInit::OnDrop { .. }
                | GuardInit::TryLock {
                    on_locked: OnLocked::Else(_) | OnLocked::Try,
                    ..
                },
            ..
        }
    )
}

/// `list`'s statements, going on into the scope of each guard whose scope is the rest of its
/// block.
fn guard_scope(list: &[V2Stmt]) -> impl Iterator<Item = &V2Stmt> {
    let mut list = list;
    let mut next = 0;
    std::iter::from_fn(move || {
        let s = list.get(next)?;
        next += 1;
        if scope_goes_on(s)
            && let V2Stmt::Guard { body, .. } = s
        {
            list = body;
            next = 0;
        }
        Some(s)
    })
}

/// Whether every path through `list` releases guard `name` (`drop` / `defuse`) before it can
/// leave: its closure never runs when the scope ends.
fn releases_on_every_path(list: &[V2Stmt], name: &str) -> bool {
    for s in list {
        if releases_always(s, name) {
            return true;
        }
        if may_leave(s) {
            return false;
        }
    }
    false
}

/// Whether every path through `s` releases guard `name`.
fn releases_always(s: &V2Stmt, name: &str) -> bool {
    let every = |b: &[V2Stmt]| releases_on_every_path(b, name);
    match s {
        V2Stmt::Release { name: n, .. } => n == name,
        V2Stmt::If {
            then_body,
            else_body,
            ..
        }
        | V2Stmt::IfLetSome {
            then_body,
            else_body,
            ..
        } => every(then_body) && every(else_body),
        V2Stmt::Block { body, .. } => every(body),
        V2Stmt::Guard { init, body, .. } => match init {
            GuardInit::OnDrop { .. } => every(body),
            GuardInit::TryLock { on_locked, .. } => {
                on_locked.body().is_some_and(every) && every(body)
            }
        },
        _ => false,
    }
}

/// Whether control may leave the list from `s` or a statement nested in it (a jump, an
/// error exit, a `?`, a lock's `?`, or a `raw` block, which may jump anywhere).
fn may_leave(s: &V2Stmt) -> bool {
    matches!(
        s,
        V2Stmt::Return { .. }
            | V2Stmt::ReturnError { .. }
            | V2Stmt::Break { .. }
            | V2Stmt::Continue { .. }
            | V2Stmt::RawAir { .. }
            | V2Stmt::Guard {
                init: GuardInit::TryLock {
                    on_locked: OnLocked::Try,
                    ..
                },
                ..
            }
    ) || stmt_exprs(s)
        .into_iter()
        .any(|e| expr_any(e, &mut |x| matches!(x, V2Expr::Try { .. })))
        || nested_lists(s).into_iter().any(|b| b.iter().any(may_leave))
}
