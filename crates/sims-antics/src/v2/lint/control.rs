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
        // A `let` in this list ends with it: a shadowing binding's handle state does not
        // leak out (stores to outer bindings do).
        let declared: BTreeSet<String> = list
            .iter()
            .filter_map(|s| match s {
                V2Stmt::Let { name, .. }
                | V2Stmt::LetSome { name, .. }
                | V2Stmt::LetUninit { name, .. } => Some(name.clone()),
                _ => None,
            })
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
            let mut found = false;
            walk_expr(e, &mut |x| {
                found |= matches!(x, V2Expr::Call { callee, .. }
                    if is_ident(callee, "find_best_interaction"));
            });
            found
        };
        let mut ended = false;
        // The `defer` bodies of this list, run when control leaves it, each with the handles
        // held where it was registered (a later `let` may shadow one it names).
        let mut defers: Vec<(&[V2Stmt], BTreeSet<String>)> = Vec::new();
        // Whether the state where control leaves the list is `clobbered`: it is at the list's
        // end, or at a jump statement in it that leaves. A compound statement that leaves (an
        // `if` whose branches return, an endless loop) leaves it in states not told apart.
        let mut exit_known = !self.raw_edges;
        for (i, s) in list.iter().enumerate() {
            // A local that takes this object's handle before any reassignment holds it
            // (`let saved = stack_obj;`), and assigning it back restores `self`.
            let handle = |e: &V2Expr| is_ident(e, "stack_obj") || is_ident(e, "self");
            match s {
                V2Stmt::Let { name, init, .. } => {
                    if clobbered.is_none() && handle(init) {
                        self.self_handles.insert(name.clone());
                    } else {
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
            if let V2Stmt::IfLetSome {
                name,
                then_body,
                else_body,
                ..
            } = s
            {
                // `if let Some(x)` binds a new `x` in its `then` block alone: an outer `x`
                // holding this object's handle is hidden there, and back after it.
                let held = self.self_handles.remove(name);
                inner_ended |= self.clobber_walk(then_body, clobbered).0;
                if held {
                    self.self_handles.insert(name.clone());
                } else {
                    self.self_handles.remove(name);
                }
                inner_ended |= self.clobber_walk(else_body, clobbered).0;
            } else if let V2Stmt::Block { label, body, .. } = s {
                // A block's body runs from its start. When control leaves it only by falling
                // off its end (or a last `break 'b;`), the state there goes on past the
                // block. Otherwise the paths past it are not told apart: as for an `if`, a
                // restore or report anywhere in it ends the state, and else it stands.
                let own_break = matches!(body.last(),
                    Some(V2Stmt::Break { label: Some(l), .. }) if l == label);
                let run = &body[..body.len() - usize::from(own_break)];
                let straight =
                    !self.raw_edges && !jumps_to(run, label) && !run.iter().any(stmt_leaves);
                let (body_ended, out) = self.clobber_walk(body, clobbered);
                if straight {
                    ended |= body_ended;
                    clobbered = out;
                } else {
                    inner_ended |= body_ended;
                }
            } else if let V2Stmt::Defer { body, .. } = s {
                // A `defer` body runs when control leaves this list, after what follows.
                defers.push((body, self.self_handles.clone()));
            } else {
                for b in stmt_blocks(s) {
                    inner_ended |= self.clobber_walk(b, clobbered).0;
                }
            }
            if inner_ended {
                clobbered = None;
                ended = true;
            }
            // An endless loop may never end the list (it has no cleanups to run then). A
            // counted `do` loop is one too, as the `loop` it is written as.
            if matches!(
                s,
                V2Stmt::While {
                    cond: V2Expr::Bool(_, true),
                    ..
                } | V2Stmt::CountedFor { .. }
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
        if !defers.is_empty() && !exit_known {
            clobbered = None;
        }
        for (body, held) in defers.into_iter().rev() {
            // A handle held at registration or now may be the one the body names: either
            // counts as a restore (a superset only hides findings).
            let now = self.self_handles.clone();
            self.self_handles.extend(held);
            let (body_ended, out) = self.clobber_walk(body, clobbered);
            self.self_handles.extend(now);
            ended |= body_ended;
            // The cleanups may never run, or run from states not told apart: each is checked
            // alone, and none hands its state on.
            if exit_known {
                clobbered = out;
            }
        }
        (ended, clobbered)
    }

    fn report_clobber(&mut self, use_at: Span, clobber_at: Span) {
        self.emit(
            STACK_OBJ_CLOBBER_AFTER_SELF,
            use_at,
            format!(
                "`self` here is the object `stack_obj` was set to on line {}, not this object",
                clobber_at.line
            ),
            Some("in a Sim-context body `self` follows `stack_obj`. To act on the other object, write `stack_obj.<field>` (`stack_obj.attr[N]` for a state) — it compiles to the same operand and says so; to act on this object, restore it first with `stack_obj = self;` (or a handle saved before the swap)".to_owned()),
            None,
            None,
        );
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
        // A `defer` runs its block before each `return`, so the two forms lower
        // differently.
        // Only one test, or `a && b` of two: a longer chain lowers `return` through a
        // local. Inside `with lock` (or `defer`, `animate`) `return` leaves through the
        // block's exit, after the test.
        if may_fold(cond) || self.body_has_defer || self.in_block > 0 || !one_or_two_tests(cond) {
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

    /// `negated_comparison`: an `if` / `while` testing `!(a op b)` whose both successors
    /// run a node before the tree can end, so the flipped compare's opposite result is
    /// never the tree's last result.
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
        let (states, consts) = (&self.states, &self.consts);
        let quiet = |s: Option<&V2Stmt>| {
            s.is_some_and(|s| {
                runs_a_quiet_node(s, sim, &|f| states.contains_key(f), &|n| consts.contains(n))
            })
        };
        if !(quiet(on_true) && quiet(on_false)) {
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
            Some("v2 keeps `!(a op b)` as the negated compare node with its branches swapped (the opposite last-result polarity); this one is only reported because both branches go on to a plain store that cannot fault, so the node's own result is never the tree's last result. Before a call, a primitive, `sleep` or the tree's end the result is observable, and that is not reported. If you mirror an original tree's node bytes on purpose, allow this lint".to_owned()),
            fix,
        );
    }

    pub(super) fn collapsible_chain(&mut self, s: &V2Stmt) {
        let mut key: Option<String> = None;
        let mut values: Vec<String> = Vec::new();
        let mut scrutinee: Option<&V2Expr> = None;
        let mut patterns: Vec<&V2Expr> = Vec::new();
        let mut has_else = false;
        let mut cur = s;
        while let V2Stmt::If {
            cond, else_body, ..
        } = cur
        {
            let V2Expr::Binary {
                lhs,
                op: V2BinOp::Eq,
                rhs,
                ..
            } = cond
            else {
                return;
            };
            let (Some(k), Some(v)) = (place_key(lhs), pattern_text(rhs)) else {
                return;
            };
            scrutinee = Some(lhs);
            patterns.push(rhs);
            if key.as_ref().is_some_and(|x| *x != k) || values.contains(&v) {
                return;
            }
            key = Some(k);
            values.push(v);
            match else_body.as_slice() {
                [next @ V2Stmt::If { .. }] => cur = next,
                [] => break,
                _ => {
                    has_else = true;
                    break;
                }
            }
        }
        if values.len() < 3 {
            return;
        }
        let (Some(key), Some(scrutinee)) = (key, scrutinee) else {
            return;
        };
        if !self.matchable(scrutinee, &patterns) {
            return;
        }
        let arms: Vec<String> = values.iter().map(|v| format!("{v} => {{ ... }}")).collect();
        let fallback = if has_else { "_ => { ... }" } else { "_ => {}" };
        self.emit(
            COLLAPSIBLE_IF_CHAIN,
            stmt_span(s),
            format!("{} `if`s test `{key}` against one value each", values.len()),
            Some(format!(
                "write a `match`: `match {key} {{ {} {fallback} }}`",
                arms.join(" ")
            )),
            None,
            None,
        );
    }

    /// Whether `match scrutinee { patterns.. }` would compile: integer literals against an
    /// `i16` place (`temp[N]`, `param[N]`, an `i16` state), or variants of one resolved enum
    /// against a state of that enum. Places of unknown or other types are not judged.
    fn matchable(&self, scrutinee: &V2Expr, patterns: &[&V2Expr]) -> bool {
        let ty = match scrutinee {
            V2Expr::Index { base, .. } if is_ident(base, "temp") || is_ident(base, "param") => {
                StateType::I16
            }
            V2Expr::Field { base, field, .. } if is_ident(base, "self") => {
                match self.states.get(field) {
                    Some(Some(ty)) => ty.clone(),
                    _ => return false,
                }
            }
            _ => return false,
        };
        match ty {
            StateType::I16 => patterns
                .iter()
                .all(|p| pattern_text(p).is_some() && !matches!(p, V2Expr::Path(..))),
            StateType::Named(e) => patterns.iter().all(|p| match p {
                V2Expr::Path(_, segs) => {
                    segs.len() == 2
                        && segs[0] == e
                        && matches!(self.enums.get(&e), Some(Some(vs)) if vs.contains(&segs[1]))
                }
                _ => false,
            }),
            _ => false,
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
