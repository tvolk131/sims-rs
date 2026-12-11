//! Guards, bodies, trees, dialog local slots, frame args, and the statement and expression walks.

use super::*;

impl FileLinter<'_> {
    /// Lints a guard; `params` are those of the functional it guards, which it sees too.
    pub(super) fn lint_guard(
        &mut self,
        guard: Option<&GuardDecl>,
        params: &[sims_antics::v2::ast::FnParam],
    ) {
        let Some(g) = guard else {
            return;
        };
        self.enter_context(
            std::iter::once(g.sim_binding.as_str()).chain(
                params
                    .iter()
                    .filter(|p| p.ty == V2Type::Sim)
                    .map(|p| p.name.as_str()),
            ),
            true,
            false,
        );
        self.bind(g.autonomous_binding.iter().map(String::as_str));
        self.bind(
            params
                .iter()
                .filter(|p| p.ty != V2Type::Sim)
                .map(|p| p.name.as_str()),
        );
        match &g.kind {
            GuardBody::Expr(e) => self.lint_expr(e),
            GuardBody::Block(b) => self.lint_body(b, BodyCx { sim: true }),
        }
        self.leave_context();
    }

    pub(super) fn lint_body(&mut self, body: &[V2Stmt], cx: BodyCx) {
        self.body += 1;
        self.sim_body = cx.sim;
        self.temp_places = temp_binding::temp_places(body);
        self.body_has_glue = false;
        self.raw_declared.clear();
        self.raw_edges = false;
        walk_stmts(body, &mut |s| {
            // A guard's drop runs before each exit.
            self.body_has_glue |= matches!(s, V2Stmt::Guard { .. });
            if let V2Stmt::RawAir { code, .. } = s {
                self.raw_declared.extend(raw_locals(code));
                let clean = air_code_only(code);
                self.raw_edges |= clean.contains("->") || clean.contains("goto");
            }
        });
        self.raw_blocks.clear();
        (self.draw_sites, self.draw_opaque) = draw_sites(body);
        self.lint_list(body, false, false);
        self.manual_range_loops(body);
        self.raw_syntax_body();
        if cx.sim && !keeps_entry_object(body) {
            self.self_handles.clear();
            self.clobber_walk(body, None);
        }
        self.dialog_local_slots();
        self.tree = None;
    }

    /// Sets up [`TreeCx`] for the tree `id` / `label` (its `.air` label) of the current
    /// object, whose body is `body`.
    pub(super) fn enter_tree(&mut self, id: Option<u16>, label: &str, body: &[V2Stmt]) {
        let frame = self.object.as_ref().and_then(|o| {
            let frames = self.frames.as_ref()?;
            let list = frames
                .get(o)
                .or_else(|| frames.values().next().filter(|_| frames.len() == 1))?;
            id.and_then(|id| list.iter().find(|f| f.id == id))
                .or_else(|| {
                    let mut named = list
                        .iter()
                        .filter(|f| !label.is_empty() && f.label == label);
                    named.next().filter(|_| named.next().is_none())
                })
                .cloned()
        });
        let mut tokens: BTreeMap<usize, Vec<(Span, String, String)>> = BTreeMap::new();
        let mut lets = BTreeSet::new();
        let mut unknown_strings = false;
        let string_tables_by_name = &self.string_tables_by_name;
        let dialog_strings = &self.dialog_strings;
        let tables = &self.tables;
        let mut note = |span: Span, text: &str, from: String| {
            for (token, slot) in local_tokens(text) {
                tokens
                    .entry(slot)
                    .or_default()
                    .push((span, token, from.clone()));
            }
        };
        walk_stmts(body, &mut |s| {
            match s {
                V2Stmt::Let { .. }
                | V2Stmt::LetSome { .. }
                | V2Stmt::IfLetSome { .. }
                | V2Stmt::LetUninit { .. } => {
                    lets.extend(s.binding_names().cloned());
                }
                // A `raw` dialog, Set Action String or bare opcode shows strings this
                // linter does not follow.
                V2Stmt::RawAir { code, .. } => {
                    unknown_strings |= air_words(&air_code_only(code))
                        .any(|w| matches!(w, "dialog" | "action_string" | "op"));
                }
                _ => {}
            }
            // Strings reach a primitive as call arguments: a literal, a `strings`
            // entry's name, or (for a dialog) its 1-based number in `STR#` 301.
            let mut args: Vec<(&str, &V2Expr)> = Vec::new();
            for e in stmt_exprs(s) {
                walk_expr(e, &mut |x| match x {
                    V2Expr::Call {
                        callee, args: a, ..
                    } => {
                        let name = match callee.as_ref() {
                            V2Expr::Ident(_, n) => n.as_str(),
                            _ => "",
                        };
                        // Show String's text is presentation: the VM formats no token.
                        if name == "show_string" {
                            return;
                        }
                        // Set Action String formats string `index` (from 1) of `table`.
                        if matches!(name, "action_label" | "action_string") {
                            let text = match a.as_slice() {
                                [t, i] => match (&t.value, &i.value) {
                                    (V2Expr::Int(_, t), V2Expr::Int(_, i)) => {
                                        usize::try_from(*i - 1)
                                            .ok()
                                            .and_then(|idx| tables.get(t)?.get(idx))
                                            .map(|text| (*t, *i, text))
                                    }
                                    _ => None,
                                },
                                _ => None,
                            };
                            match text {
                                Some((t, i, text)) => {
                                    note(x.span(), text, format!("string {i} of table {t}"));
                                }
                                // A table this file does not hold, or not by number.
                                None => unknown_strings = true,
                            }
                            return;
                        }
                        if matches!(callee.as_ref(), V2Expr::Path(_, segs) if segs.first().map(String::as_str) == Some("Dialog"))
                        {
                            return;
                        }
                        args.extend(a.iter().map(|a| (name, &a.value)));
                    }
                    V2Expr::MethodCall { args: a, .. } => {
                        if let Some(chain) = sims_antics::v2::lower::extract_builder_chain(x)
                            && chain.noun == "Dialog"
                            && chain.terminal == "show"
                        {
                            match chain.ctor {
                                "ok" | "message" | "yes_no" | "yes_no_cancel" | "three_choice"
                                | "text_entry" | "icon" => {
                                    for a in chain.ctor_args {
                                        args.push(("dialog", &a.value));
                                    }
                                }
                                "custom" => {
                                    for a in chain.ctor_args.iter().skip(1) {
                                        args.push(("dialog", &a.value));
                                    }
                                }
                                _ => {}
                            }
                            for &(m, margs, _, _) in &chain.modifiers {
                                match (m, margs) {
                                    ("buttons", [a]) => {
                                        if let V2Expr::Tuple(_, items) = &a.value {
                                            args.extend(items.iter().map(|v| ("dialog", v)));
                                        }
                                    }
                                    (
                                        "title" | "message" | "text" | "mode4_str" | "button1"
                                        | "button2" | "button3",
                                        [a],
                                    ) => args.push(("dialog", &a.value)),
                                    _ => {}
                                }
                            }
                            return;
                        }
                        if sims_antics::v2::lower::extract_builder_chain(x)
                            .is_some_and(|c| c.noun == "Dialog")
                        {
                            return;
                        }
                        args.extend(a.iter().map(|a| ("", &a.value)));
                    }
                    _ => {}
                });
            }
            for (callee, value) in args {
                match value {
                    V2Expr::Str(span, text) => note(*span, text, "this string".to_owned()),
                    V2Expr::Index { span, base, index } => {
                        if let V2Expr::Ident(_, tname) = base.as_ref() {
                            if let Some((_, entries)) = string_tables_by_name.get(tname) {
                                if let V2Expr::Int(_, idx) = index.as_ref()
                                    && let Some(text) =
                                        usize::try_from(*idx).ok().and_then(|i| entries.get(i))
                                {
                                    note(*span, text, format!("string `{tname}[{idx}]`"));
                                } else {
                                    unknown_strings = true;
                                }
                            } else if callee == "dialog" {
                                // A `#[strings]` const from a foreign template: its text is unknown here.
                                unknown_strings = true;
                            }
                        }
                    }
                    V2Expr::Int(span, n) if callee == "dialog" && *n > 0 => {
                        match usize::try_from(*n - 1)
                            .ok()
                            .and_then(|i| dialog_strings.get(i))
                        {
                            Some(text) => note(*span, text, format!("dialog string {n}")),
                            // The object's own `STR#` 301 (a spliced resource), not this
                            // file's: its tokens are unknown.
                            None => unknown_strings = true,
                        }
                    }
                    _ => {}
                }
            }
        });
        self.tree = Some(TreeCx {
            frame,
            tokens,
            lets,
            unknown_strings,
        });
    }

    /// Whether a `$Local:N` token of the current tree's strings reads `name`'s slot (or,
    /// with no frame to check, whether the tree's strings have any such token). Always,
    /// when the tree shows strings by number that this file does not hold.
    pub(super) fn read_by_string_token(&self, name: &str) -> bool {
        let Some(t) = &self.tree else {
            return false;
        };
        if t.unknown_strings {
            return true;
        }
        if t.tokens.is_empty() {
            return false;
        }
        let Some(f) = &t.frame else {
            return true;
        };
        t.tokens.keys().any(|&n| {
            f.slots
                .get(n)
                .is_some_and(|s| let_source_name(s) == Some(name))
        })
    }

    /// For a local nothing reads in a tree whose strings have `$Local:N` tokens: which
    /// slots they read, and which slot the local is on.
    pub(super) fn string_token_note(&self, name: &str) -> Option<String> {
        let t = self.tree.as_ref()?;
        let frame = t.frame.as_ref()?;
        if t.tokens.is_empty() {
            return None;
        }
        let read: Vec<String> = t
            .tokens
            .iter()
            .filter_map(|(slot, uses)| {
                uses.first()
                    .map(|(_, token, _)| format!("`{token}` (slot {slot})"))
            })
            .collect();
        let on = frame
            .slots
            .iter()
            .position(|s| let_source_name(s) == Some(name))
            .map_or_else(String::new, |n| format!("; `{name}` is on slot {n}"));
        Some(format!("this tree's strings read {}{on}", read.join(", ")))
    }

    /// `dialog_local_slot_mismatch`: every `$Local:N` token of the current tree's strings
    /// must read a slot that holds one of the tree's own `let`s (or a raw `local[N]`).
    fn dialog_local_slots(&mut self) {
        let Some(t) = self.tree.take() else {
            return;
        };
        let Some(frame) = &t.frame else {
            return;
        };
        let layout = || {
            let shown: Vec<String> = frame
                .slots
                .iter()
                .enumerate()
                .map(|(i, s)| match let_source_name(s) {
                    Some(name) => format!("{i} `{name}`"),
                    None if s.starts_with("local[") => format!("{i} raw"),
                    None => format!("{i} `{s}` (compiler)"),
                })
                .collect();
            if shown.is_empty() {
                "this tree has no locals".to_owned()
            } else {
                format!("this tree's local slots: {}", shown.join(", "))
            }
        };
        for (slot, uses) in &t.tokens {
            let Some((at, token, from)) = uses.first() else {
                continue;
            };
            let what = match frame.slots.get(*slot) {
                None => format!("no local: the frame has {} slot(s)", frame.slots.len()),
                Some(s) if s.starts_with("local[") => continue,
                Some(s) => match let_source_name(s) {
                    Some(name) if t.lets.contains(name) => continue,
                    Some(name) => format!(
                        "`{name}`, which is not a `let` of this tree (an inlined helper's local)"
                    ),
                    None => format!("the compiler temporary `{s}`"),
                },
            };
            self.emit(
                DIALOG_LOCAL_SLOT_MISMATCH,
                *at,
                format!("`{token}` in {from} reads local slot {slot}, which holds {what}"),
                Some(format!("declare the `let` the string shows so that it lands on slot {slot}: locals take slots in the order the lowered tree declares them, after any raw `local[N]`, compiler temporaries included (`sims-antics expand` shows the order)")),
                None,
                Some(format!("{}. The verifier compares the dialog primitive, not the slots its string tokens read, so a shifted slot proves and shows the wrong value", layout())),
            );
        }
    }

    /// `missing_sim_frame_args`: a `(sim: Sim)` tree with no parameters whose `raw` blocks
    /// read `param[n]` past its `#[frame(args = )]`.
    pub(super) fn missing_sim_frame_args(&mut self, t: &sims_antics::v2::ast::TreeMemberDecl) {
        if t.sim_binding.is_none() || !t.params.is_empty() {
            return;
        }
        // A pinned `#[frame(args = )]` declares the frame (a read past it does not compile).
        if t.frame.as_ref().is_some_and(|f| f.args.is_some()) {
            return;
        }
        let args = 0usize;
        let mut hit: Option<(Span, i64)> = None;
        walk_stmts(&t.body, &mut |s| {
            if let V2Stmt::RawAir { span, code } = s {
                for (word, n) in raw_index_words(&strip_air_comments(code)) {
                    // A frame has at most 255 argument words; a larger index is the
                    // compiler's to reject.
                    if word == "param"
                        && usize::try_from(n).is_ok_and(|n| n >= args && n < 256)
                        && hit.is_none_or(|(_, m)| n > m)
                    {
                        hit = Some((hit.map_or(*span, |(at, _)| at), n));
                    }
                }
            }
        });
        let Some((at, n)) = hit else {
            return;
        };
        self.emit(
            MISSING_SIM_FRAME_ARGS,
            at,
            format!(
                "this Sim tree's `raw` block reads `param[{n}]`, but the tree declares no argument words"
            ),
            Some(format!(
                "declare its arguments: pin `#[frame(args = {})]` (or the original's count), or declare the parameters; `(sim: Sim)` is the frame's Sim, not an argument word",
                n + 1
            )),
            None,
            Some("the compiled header takes its argument count from the raw read alone, and only a caller that passes its temps (`unsafe { call_with_temps!(..) }`) fills those words; a lifted tree keeps the original's `#[frame(args = N)]` so the count matches".to_owned()),
        );
    }

    /// Lints one statement list. `elif` marks the `else if` tail of a chain checked above. `follows`: whether code runs after the list ends (it
    /// is nested in a list that goes on, or is a loop body).
    fn lint_list(&mut self, list: &[V2Stmt], elif: bool, follows: bool) {
        // Names a statement binds are in scope from the next statement to the list's end.
        let outer = self.scope();
        self.unreachable_code(list);
        self.collapsible_guard_chains(list, elif);
        for (i, s) in list.iter().enumerate() {
            if !(elif && i == 0) {
                self.collapsible_chain(s);
            }
            self.collapsible_if(s);
            self.collapsible_duplicate_else(s);
            self.collapsible_same_arms(s);
            // An `else`'s only chain is its parent's `else if` (or `collapsible_else_if`
            // makes it one): what follows it is not what follows its branches.
            if !(elif && i == 0) {
                self.hoist_common_tail(s, !follows && i + 1 == list.len());
            }
            self.lint_stmt(s);
            self.redundant_bool_return(list, i);
            self.redundant_else(list, i, elif);
            self.negated_comparison(list, i);
            self.manual_while(s);
            self.never_loop(s);
            self.prefer_random_value(s);
            self.prefer_rel_value(list, i);
            self.prefer_if_let(list, i);
            self.separate_let_init(list, i);
            self.separate_let_run(list, i);
            self.if_same_then_else(s);
            self.needless_if(s);
            self.prefer_std_rng(list, i);
            let after = i + 1 < list.len() || follows;
            if let V2Stmt::RawAir { span, code } = s
                && after
            {
                self.raw_bare_call(*span, code);
            }
            self.unused_let(list, i);
            self.unread_anim_event(list, i);
            self.manual_anim_loop(list, i);
            self.manual_any(list, i);
            self.manual_any_cursor(list, i);
            self.let_mut(list, i);
            match s {
                V2Stmt::If {
                    then_body,
                    else_body,
                    ..
                } => {
                    self.lint_list(then_body, false, after);
                    let is_elif = matches!(
                        else_body.as_slice(),
                        [V2Stmt::If { .. } | V2Stmt::IfLetSome { .. }]
                    );
                    self.lint_list(else_body, is_elif, after);
                }
                // `if let Some(v) = f()` binds `v` in its `then` block alone.
                V2Stmt::IfLetSome {
                    then_body,
                    else_body,
                    ..
                } => {
                    let before = self.scope();
                    for name in s.binding_names() {
                        self.bind_name(name, false);
                    }
                    self.lint_list(then_body, false, after);
                    self.restore_scope(before);
                    let is_elif = matches!(
                        else_body.as_slice(),
                        [V2Stmt::If { .. } | V2Stmt::IfLetSome { .. }]
                    );
                    self.lint_list(else_body, is_elif, after);
                }
                V2Stmt::ForEach {
                    binding,
                    iter,
                    cancel_on_abort,
                    body,
                    else_body,
                    ..
                } => {
                    let before = self.scope();
                    self.in_cancel_loop += usize::from(*cancel_on_abort);
                    self.bind_name(
                        binding,
                        matches!(
                            iter.base(),
                            ForEachIter::LotObjects | ForEachIter::SetToNext { .. }
                        ),
                    );
                    self.lint_list(body, false, true);
                    self.in_cancel_loop -= usize::from(*cancel_on_abort);
                    self.restore_scope(before);
                    if let Some(else_body) = else_body {
                        self.lint_list(else_body, false, after);
                    }
                }
                other => {
                    // A loop body goes back to its test.
                    let looped = matches!(other, V2Stmt::While { .. } | V2Stmt::ForEach { .. });
                    let has_closure = matches!(
                        other,
                        V2Stmt::Expr { expr, .. } | V2Stmt::Let { init: expr, .. }
                            if !sims_antics::v2::specialize::closure_bodies(expr).is_empty()
                    );
                    let block = matches!(other, V2Stmt::Guard { .. }) || has_closure;
                    let cancel_loop = matches!(
                        other,
                        V2Stmt::While {
                            cancel_on_abort: true,
                            ..
                        }
                    );
                    let quarantine = matches!(
                        other,
                        V2Stmt::Block {
                            is_unsafe: true,
                            ..
                        }
                    );
                    let guard = matches!(other, V2Stmt::Guard { .. });
                    self.in_block += usize::from(block);
                    self.in_guard += usize::from(guard);
                    self.in_unsafe += usize::from(quarantine);
                    self.in_cancel_loop += usize::from(cancel_loop);
                    let before = self.scope();
                    if let V2Stmt::Expr { expr, .. } | V2Stmt::Let { init: expr, .. } = other {
                        let mut params = Vec::new();
                        walk_expr(expr, &mut |x| {
                            if let V2Expr::Closure { param, .. } = x {
                                params.push(param.as_str());
                            }
                        });
                        for p in params {
                            self.bind_name(p, false);
                        }
                    }
                    // A search's closure (`objs.any(|p| test)`) holds its test, a value: no
                    // statement list to lint.
                    let mut tests: Vec<&[V2Stmt]> = Vec::new();
                    for e in stmt_exprs(other) {
                        walk_expr(e, &mut |x| {
                            if let V2Expr::MethodCall { method, args, .. } = x
                                && matches!(method.as_str(), "any" | "find")
                                && let [a] = args.as_slice()
                                && let V2Expr::Closure { body, .. } = &a.value
                            {
                                tests.push(body);
                            }
                        });
                    }
                    let negating = match other {
                        V2Stmt::While { body, .. }
                            if super::redundant_else::negates_a_guard(body) =>
                        {
                            Some(body.as_ptr())
                        }
                        _ => None,
                    };
                    self.negating_loops.extend(negating);
                    for b in stmt_blocks(other) {
                        if !tests.iter().any(|t| std::ptr::eq(*t, b)) {
                            let quiet = self.unsafe_exprs_enclosing_block(other, b);
                            self.in_unsafe += quiet;
                            self.lint_list(b, false, after || looped);
                            self.in_unsafe -= quiet;
                        }
                    }
                    if negating.is_some() {
                        self.negating_loops.pop();
                    }
                    self.restore_scope(before);
                    self.in_block -= usize::from(block);
                    self.in_guard -= usize::from(guard);
                    self.in_unsafe -= usize::from(quarantine);
                    self.in_cancel_loop -= usize::from(cancel_loop);
                }
            }
            if matches!(
                s,
                V2Stmt::Let { .. } | V2Stmt::LetSome { .. } | V2Stmt::LetUninit { .. }
            ) {
                for name in s.binding_names() {
                    self.bind_name(name, false);
                }
            }
        }
        self.restore_scope(outer);
    }

    fn lint_stmt(&mut self, s: &V2Stmt) {
        self.stmt = Some(stmt_span(s));
        self.stmt_flows = matches!(
            s,
            V2Stmt::Let { .. }
                | V2Stmt::LetSome { .. }
                | V2Stmt::IfLetSome { .. }
                | V2Stmt::ForEach { .. }
                | V2Stmt::Match { .. }
        );
        self.written.clear();
        self.assigned = None;
        if let V2Stmt::Assign { target, value, .. } = s {
            self.written.insert(addr(target));
            self.assigned = Some(addr(value));
        }
        for e in stmt_exprs(s) {
            self.lint_expr(e);
        }
        if let V2Stmt::Assign {
            target,
            op: V2AssignOp::Set,
            value,
            ..
        } = s
        {
            self.engine_enum_constant(target, value);
            self.direction_mask_constant(target, value);
        }
        if let V2Stmt::Assign {
            target,
            op: op @ (V2AssignOp::FlagSet | V2AssignOp::FlagClear),
            value,
            ..
        } = s
        {
            self.flag_constant(target, value);
            let (op, method) = if *op == V2AssignOp::FlagSet {
                ("set_bit", "set")
            } else {
                ("clear_bit", "clear")
            };
            self.flag_method(target, value, op, method);
        }
        self.written.clear();
        self.assigned = None;
        self.prefer_question_mark(s);
        self.unconditional_trap(s);
        self.unused_label(s);
        self.unused_unsafe(s);
        self.pad4_outside_unsafe(s);
        if let V2Stmt::If { else_body, .. } | V2Stmt::IfLetSome { else_body, .. } = s
            && let [V2Stmt::If { span, .. } | V2Stmt::IfLetSome { span, .. }] = else_body.as_slice()
        {
            self.collapsible_else_if(*span);
        }
        match s {
            // `while true cancel_on_abort` leaves when the Sim's interaction is cancelled,
            // and `loop` has no such form.
            V2Stmt::While {
                span,
                cond: V2Expr::Bool(_, true),
                cancel_on_abort: false,
                body,
                label,
            } => {
                if self.text_at(*span).starts_with("while") {
                    let fix = self.while_true_fix(*span);
                    self.emit_with_fix(
                        WHILE_TRUE,
                        *span,
                        "`while true` is spelled `loop` in v2".to_owned(),
                        Some("write `loop { ... }`; it lowers to the same tree".to_owned()),
                        Some("loop".to_owned()),
                        None,
                        fix,
                    );
                }
                if !self.loop_exits_or_yields(label.as_deref(), body) {
                    self.warn(
                        UNBOUNDED_LOOP_WITHOUT_YIELD,
                        *span,
                        "this loop never exits and never yields".to_owned(),
                        Some("add `idle(n);` / `sleep(n);` inside it, or a `break` / `return`; a loop that never yields runs until the VM's per-tick iteration limit errors the object out".to_owned()));
                }
            }
            V2Stmt::Match {
                scrutinee, arms, ..
            } => {
                let pats: Vec<&MatchPattern> = arms.iter().map(|a| &a.pattern).collect();
                self.enum_wildcard(&pats);
                self.engine_match_constants(scrutinee, &pats);
            }
            V2Stmt::Expr { span, expr } => {
                self.dropped_bool_call(*span, expr);
                self.prefer_method_syntax(expr);
            }
            // `let _ = f(..);` drops the call's result on purpose (no `dropped_bool_call`),
            // and the call may still have a method form.
            V2Stmt::Let { name, init, .. } if name == "_" => self.prefer_method_syntax(init),
            V2Stmt::RawAir { span, code } => {
                self.raw_builtin(*span, code);
                self.raw_blocks.push((*span, code.clone()));
            }
            _ => {}
        }
    }

    fn lint_expr(&mut self, e: &V2Expr) {
        let mut found: Vec<&V2Expr> = Vec::new();
        walk_expr(e, &mut |x| {
            if let V2Expr::MutRef { inner, .. } = x {
                found.push(inner);
            }
        });
        for inner in found {
            self.written.insert(addr(inner));
        }
        self.lint_expr_node(e, None);
    }

    fn lint_expr_node(&mut self, x: &V2Expr, parent: Option<&V2Expr>) {
        let unsafe_expr = matches!(x, V2Expr::Unsafe { .. });
        if let V2Expr::Unsafe { span, inner } = x {
            self.unused_unsafe_expr(*span, inner, parent);
        }
        self.untyped_engine_field(x, parent);
        self.object_tree_me_field(x, parent);
        self.prefer_prelude_shorthand(x);
        self.prefer_std_predicate(x, parent);
        self.prefer_std_rel(x);
        self.purity_access(x, parent);
        match x {
            V2Expr::Binary {
                lhs,
                op: V2BinOp::FlagTest,
                rhs,
                ..
            } => {
                self.flag_constant(lhs, rhs);
                self.flag_method(lhs, rhs, "has_bit", "contains");
            }
            V2Expr::Binary {
                lhs,
                op: V2BinOp::Eq | V2BinOp::Ne,
                rhs,
                ..
            } => {
                self.world_enum_constant(lhs, rhs);
                self.direction_mask_constant(lhs, rhs);
                self.engine_enum_constant(lhs, rhs);
                self.engine_enum_constant(rhs, lhs);
            }
            V2Expr::Call { .. } | V2Expr::MethodCall { .. } => {
                self.call_constants(x);
                self.builder_constants(x);
            }
            V2Expr::Int(span, v) if *v > 0xFFFF => {
                let text = self.text_at(*span);
                if text.starts_with("0x") || text.starts_with("0X") {
                    self.emit(
                        MAGIC_GUID_LITERAL,
                        *span,
                        format!("inline GUID literal `{}`", hex_guid(*v)),
                        Some(format!(
                            "name it: `const SOME_OBJECT = {};` and use the name here",
                            hex_guid(*v)
                        )),
                        None,
                        None,
                    );
                }
            }
            V2Expr::Match {
                scrutinee, arms, ..
            } => {
                let pats: Vec<&MatchPattern> = arms.iter().map(|a| &a.pattern).collect();
                self.enum_wildcard(&pats);
                self.engine_match_constants(scrutinee, &pats);
            }
            V2Expr::If { else_value, .. } => {
                if let V2Expr::If { span, .. } = else_value.as_ref() {
                    self.collapsible_else_if(*span);
                }
            }
            _ => {}
        }
        self.in_unsafe += usize::from(unsafe_expr);
        for child in subexprs(x) {
            self.lint_expr_node(child, Some(x));
        }
        self.in_unsafe -= usize::from(unsafe_expr);
    }
}
