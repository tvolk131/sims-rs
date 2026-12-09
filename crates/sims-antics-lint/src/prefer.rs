//! `prefer_question_mark`, `prefer_if_let`, `prefer_method_syntax` and the prelude shorthands.

use super::*;

impl FileLinter<'_> {
    /// The name of `callee` when it surely returns `Result`: a tree or `extern` function of
    /// the file set, or a `std::globals` tree the file imports.
    fn result_callee(&self, callee: &V2Expr) -> Option<String> {
        if let Some((name, kind)) = self.call_kind(callee) {
            return (kind == RetKind::Result).then_some(name);
        }
        let V2Expr::Path(_, segs) = callee else {
            return None;
        };
        let [module, name] = segs.as_slice() else {
            return None;
        };
        if module != "globals"
            || !self.std_globals
            || self.symbols.returns.contains_key(&segs.join("::"))
        {
            return None;
        }
        std_globals()
            .iter()
            .find(|f| &f.name == name)
            .filter(|f| ret_kind(&f.ret) == RetKind::Result)
            .map(|_| segs.join("::"))
    }

    /// `prefer_question_mark` in a helper returning `Option` (v3.3 Wave 7A-1): `let Some(v)
    /// = f(..) else { return None; };` is `let v = f(..)?;`, which lowers the same way (`?`
    /// on an `Option` returns `None` from such a helper). Closures are not looked into.
    pub(super) fn prefer_option_question_mark(&mut self, body: &[V2Stmt]) {
        for s in body {
            self.option_let_else_question_mark(s);
            if !matches!(
                s,
                V2Stmt::Let { .. } | V2Stmt::Expr { .. } | V2Stmt::Assign { .. }
            ) {
                for b in sims_antics::v2::specialize::stmt_bodies(s) {
                    self.prefer_option_question_mark(b);
                }
            }
        }
    }

    fn option_let_else_question_mark(&mut self, s: &V2Stmt) {
        let V2Stmt::LetSome {
            span,
            name,
            tuple: None,
            ty: None,
            init,
            else_body,
        } = s
        else {
            return;
        };
        let [
            V2Stmt::Return {
                value: Some(V2Expr::Ident(_, none)),
                bare_error: false,
                ..
            },
        ] = else_body.as_slice()
        else {
            return;
        };
        if none != "None" {
            return;
        }
        let src = self.source;
        let open = match init {
            V2Expr::Call { span: open, .. } => self.offset(*open),
            V2Expr::MethodCall { span: dot, .. } => self
                .offset(*dot)
                .and_then(|at| src[at..].find('(').map(|rel| at + rel)),
            _ => None,
        };
        let (Some(open), Some(start), Some(call_start)) =
            (open, self.offset(*span), self.offset(expr_start(init)))
        else {
            return;
        };
        if !src[start..].starts_with("let") {
            return;
        }
        let Some(call_end) = group_end(src, open) else {
            return;
        };
        let at = skip_ws(src, call_end);
        if !src[at..].starts_with("else") {
            return;
        }
        let at = skip_ws(src, at + 4);
        if !src[at..].starts_with('{') {
            return;
        }
        let Some(block_end) = group_end(src, at) else {
            return;
        };
        let at = skip_ws(src, block_end);
        if !src[at..].starts_with(';') {
            return;
        }
        let end = at + 1;
        if has_comment(&src[start..end]) {
            return;
        }
        let text = format!("let {name} = {}?;", &src[call_start..call_end]);
        self.propose(
            PREFER_QUESTION_MARK,
            *span,
            "this `let .. else` only returns `None`".to_owned(),
            format!("write `{text}`; `?` returns `None` the same way"),
            text.clone(),
            vec![TextEdit {
                start,
                end,
                replacement: text,
            }],
            None,
        );
    }

    /// `prefer_question_mark`: `if !f(..) { panic!(); }` or
    /// `if f(..) {} else { panic!(); }` on a call that returns `Result`.
    pub(super) fn prefer_question_mark(&mut self, s: &V2Stmt) {
        let V2Stmt::If {
            span,
            cond,
            then_body,
            else_body,
        } = s
        else {
            return;
        };
        let error = |b: &[V2Stmt]| {
            matches!(
                b,
                [V2Stmt::ReturnError {
                    via: ErrorExit::Panic,
                    ..
                }]
            )
        };
        let (call, else_form) = match cond {
            V2Expr::Unary {
                op: V2UnaryOp::Not,
                inner,
                ..
            } if error(then_body) && else_body.is_empty() => (inner.as_ref(), false),
            c if then_body.is_empty() && error(else_body) => (c, true),
            _ => return,
        };
        let src = self.source;
        let (open, name) = match call {
            V2Expr::Call {
                span: open, callee, ..
            } => {
                let Some(name) = self.result_callee(callee) else {
                    return;
                };
                let Some(open) = self.offset(*open) else {
                    return;
                };
                (open, name)
            }
            V2Expr::MethodCall {
                span: dot,
                receiver,
                method,
                ..
            } if is_ident(receiver, "self") => {
                let Some(name) = self.result_callee(&V2Expr::Ident(*dot, method.clone())) else {
                    return;
                };
                let Some(dot_off) = self.offset(*dot) else {
                    return;
                };
                let Some(rel) = src[dot_off..].find('(') else {
                    return;
                };
                (dot_off + rel, format!("self.{name}"))
            }
            _ => return,
        };
        let (Some(start), Some(call_start)) = (self.offset(*span), self.offset(expr_start(call)))
        else {
            return;
        };
        // Not the `if` of an `else if`: `else f()?;` is no statement.
        if !src[start..].starts_with("if") || src[..start].trim_end().ends_with("else") {
            return;
        }
        let Some(call_end) = group_end(src, open) else {
            return;
        };
        let block = |at: usize| {
            let at = skip_ws(src, at);
            src[at..]
                .starts_with('{')
                .then(|| group_end(src, at))
                .flatten()
        };
        let Some(mut end) = block(call_end) else {
            return;
        };
        if else_form {
            let at = skip_ws(src, end);
            if !src[at..].starts_with("else") {
                return;
            }
            let Some(e) = block(at + 4) else {
                return;
            };
            end = e;
        }
        if has_comment(&src[start..end]) {
            return;
        }
        let text = format!("{}?;", &src[call_start..call_end]);
        self.propose(
            PREFER_QUESTION_MARK,
            *span,
            format!("this `if` only returns the error of `{name}`"),
            format!("write `{text}`; `?` returns the error the same way"),
            text.clone(),
            vec![TextEdit {
                start,
                end,
                replacement: text,
            }],
            None,
        );
    }

    /// The name of `callee` and the temp it leaves its value in, when it surely is an
    /// `#[ret(temp = N)] -> Option<T>` tree: of the file set, or a `std::globals` tree the
    /// file imports.
    fn option_callee(&self, callee: &V2Expr) -> Option<(String, u8)> {
        let name = match callee {
            V2Expr::Ident(_, n) => n.clone(),
            V2Expr::Path(_, segs) => segs.join("::"),
            _ => return None,
        };
        if self.symbols.returns.contains_key(&name) {
            let temp = self.symbols.option_temps.get(&name).copied().flatten()?;
            return Some((name, temp));
        }
        let V2Expr::Path(_, segs) = callee else {
            return None;
        };
        let [module, short] = segs.as_slice() else {
            return None;
        };
        if module != "globals" || !self.std_globals {
            return None;
        }
        std_globals()
            .iter()
            .find(|f| &f.name == short)
            .and_then(|f| option_temp(&f.ret))
            .map(|temp| (name, temp))
    }

    /// One past the `}` closing the block whose `{` is at byte `open`, by the lexer's tokens:
    /// comments (nested ones too), strings and `raw` blocks hold no brace that counts.
    pub(super) fn block_end(&self, open: usize) -> Option<usize> {
        let first = self
            .tokens
            .iter()
            .position(|t| t.kind == TokenKind::LBrace && self.offset(t.span) == Some(open))?;
        let mut depth = 0usize;
        for t in &self.tokens[first..] {
            match t.kind {
                TokenKind::LBrace => depth += 1,
                TokenKind::RBrace => {
                    depth = depth.checked_sub(1)?;
                    if depth == 0 {
                        return self.offset(t.span).map(|at| at + 1);
                    }
                }
                _ => {}
            }
        }
        None
    }

    /// `prefer_if_let`: `if f(..) { .. temp[N] .. }`, or `if !f(..) { return ..; }` followed
    /// by `.. temp[N] ..`, on an `#[ret(temp = N)] -> Option<T>` call: the code reads the
    /// call's value by its temp, where `if let Some(v) = f(..)` (or
    /// `let Some(v) = f(..) else { .. };`) names it. Only the reads before anything that
    /// may change the temp are renamed; the trial build keeps a rewrite only when it builds
    /// the same bytes.
    pub(super) fn prefer_if_let(&mut self, list: &[V2Stmt], i: usize) {
        let V2Stmt::If {
            span,
            cond,
            then_body,
            else_body,
        } = &list[i]
        else {
            return;
        };
        let (call, negated) = match cond {
            V2Expr::Unary {
                op: V2UnaryOp::Not,
                inner,
                ..
            } => (inner.as_ref(), true),
            c => (c, false),
        };
        let src = self.source;
        let (open, callee_name, temp) = match call {
            V2Expr::Call {
                span: open, callee, ..
            } => {
                let Some((callee_name, temp)) = self.option_callee(callee) else {
                    return;
                };
                let Some(open) = self.offset(*open) else {
                    return;
                };
                (open, callee_name, temp)
            }
            V2Expr::MethodCall {
                span: dot,
                receiver,
                method,
                ..
            } if is_ident(receiver, "self") => {
                let Some((callee_name, temp)) =
                    self.option_callee(&V2Expr::Ident(*dot, method.clone()))
                else {
                    return;
                };
                let Some(dot_off) = self.offset(*dot) else {
                    return;
                };
                let Some(rel) = src[dot_off..].find('(') else {
                    return;
                };
                (dot_off + rel, callee_name, temp)
            }
            _ => return,
        };
        let region: &[V2Stmt] = if negated {
            // `let .. else` takes an `else` block that always leaves, and binds the name
            // for the rest of the list.
            if !else_body.is_empty() || !then_body.last().is_some_and(stmt_leaves) {
                return;
            }
            &list[i + 1..]
        } else {
            then_body
        };
        let reads = value_reads(region, temp);
        if reads.is_empty() {
            return;
        }
        let (Some(start), Some(call_start)) = (self.offset(*span), self.offset(expr_start(call)))
        else {
            return;
        };
        if !src[start..].starts_with("if") || call_start < start + 2 {
            return;
        }
        // `if f(..)`, or `if !f(..)` that is no `else if` (`else let` is no statement).
        let head = &src[start + 2..call_start];
        let head_ok = if negated {
            head.trim() == "!" && !src[..start].trim_end().ends_with("else")
        } else {
            !head.is_empty() && head.trim().is_empty()
        };
        if !head_ok {
            return;
        }
        let Some(call_end) = group_end(src, open) else {
            return;
        };
        let short = callee_name.rsplit("::").next().unwrap_or(&callee_name);
        // `find_companion` -> `companion`; a one-word callee names no value.
        let word = short.rsplit('_').next().unwrap_or(short);
        let base = if word != short && fresh_word(word) {
            word
        } else {
            "value"
        };
        let taken = |n: &str| {
            self.bound.contains(n)
                || self.symbols.user_defined(n)
                || names_anywhere(list, n)
                || declares(list, n)
        };
        let Some(name) = std::iter::once(base.to_owned())
            .chain((2..10).map(|n| format!("{base}_{n}")))
            .find(|n| !taken(n))
        else {
            return;
        };
        let call_text = &src[call_start..call_end];
        let binding = format!("let Some({name}) = ");
        let mut fixes = Vec::new();
        let (suggestion, help) = if negated {
            let at = skip_ws(src, call_end);
            if !src[at..].starts_with('{') {
                return;
            }
            // The block may hold comments: the fixes go around it, not through it.
            let Some(end) = self.block_end(at) else {
                return;
            };
            fixes.push(TextEdit {
                start,
                end: call_start,
                replacement: binding.clone(),
            });
            fixes.push(TextEdit {
                start: call_end,
                end: call_end,
                replacement: " else".to_owned(),
            });
            fixes.push(TextEdit {
                start: end,
                end,
                replacement: ";".to_owned(),
            });
            let text = format!("{binding}{call_text} else {{ .. }};");
            let help = format!("write `{text}`; `{name}` is the value for the rest of the block");
            (text, help)
        } else {
            fixes.push(TextEdit {
                start: call_start,
                end: call_start,
                replacement: binding.clone(),
            });
            let text = format!("if {binding}{call_text} {{");
            let help = format!("write `{text}`; `{name}` is the value in the block");
            (text, help)
        };
        // The reads the rewrite renames, by place: later ones may read another value.
        let places: Vec<String> = reads
            .iter()
            .map(|r| {
                let at = expr_start(r);
                format!("{}:{}", at.line, at.column)
            })
            .collect();
        let help = format!(
            "{help}; rename `temp[{temp}]` to `{name}` at {} only (a later `temp[{temp}]` may \
             hold another value)",
            places.join(", ")
        );
        for r in reads {
            let (Some(a), Some(b)) = (self.offset(expr_start(r)), self.offset(r.span())) else {
                return;
            };
            if !src[b..].starts_with('[') {
                return;
            }
            let Some(e) = group_end(src, b) else {
                return;
            };
            fixes.push(TextEdit {
                start: a,
                end: e,
                replacement: name.clone(),
            });
        }
        self.propose(
            PREFER_IF_LET,
            *span,
            format!(
                "`{callee_name}` returns `Option`, and this code reads its value as `temp[{temp}]`"
            ),
            help,
            suggestion,
            fixes,
            None,
        );
    }

    /// `prefer_method_syntax`: a builtin call statement whose target has a method form:
    /// `play_sound(s, x)` is `x.play_sound(s)`, `refresh(target: 0, mode: m)` is
    /// `self.refresh(m)`.
    pub(super) fn prefer_method_syntax(&mut self, expr: &V2Expr) {
        let V2Expr::Call {
            span: open,
            callee,
            type_args,
            args,
        } = expr
        else {
            return;
        };
        let V2Expr::Ident(name_at, name) = callee.as_ref() else {
            return;
        };
        if !type_args.is_empty() || self.user_fn(name) {
            return;
        }
        let src = self.source;
        let (Some(start), Some(open)) = (self.offset(*name_at), self.offset(*open)) else {
            return;
        };
        let Some(end) = group_end(src, open) else {
            return;
        };
        let Some(parts) = split_args(src, open + 1, end - 1) else {
            return;
        };
        if parts.len() != args.len() {
            return;
        }
        let ident = |i: usize| match &args[i].value {
            V2Expr::Ident(_, n) => Some(n.clone()),
            _ => None,
        };
        // The receiver, the method, and the argument texts it keeps.
        let (receiver, method, kept): (String, &str, Vec<String>) = match name.as_str() {
            "play_sound" => {
                if args.len() != 2 {
                    return;
                }
                let Some(receiver) = ident(1) else {
                    return;
                };
                (receiver, "play_sound", vec![parts[0].to_owned()])
            }
            "stop_all_sounds" => {
                if args.len() != 1 {
                    return;
                }
                let Some(receiver) = ident(0) else {
                    return;
                };
                (receiver, "stop_all_sounds", Vec::new())
            }
            "refresh" => {
                if args.len() != 2 {
                    return;
                }
                let target = match &args[0].value {
                    V2Expr::Path(_, segs) if segs.len() == 2 && segs[0] == "RefreshTarget" => {
                        match segs[1].as_str() {
                            "Me" => Some(true),
                            "StackObject" => Some(false),
                            _ => return,
                        }
                    }
                    V2Expr::Int(_, 0) => Some(true),
                    V2Expr::Int(_, 1) => Some(false),
                    V2Expr::Ident(..) => None,
                    _ => return,
                };
                let receiver = match target {
                    None => ident(0).unwrap_or_default(),
                    Some(false) => "stack_obj".to_owned(),
                    // `me` of the tree: the object in its own tree, the Sim in a Sim's
                    // body, else (an inline helper runs in its caller's frame) `me`.
                    Some(true) if self.object_me => "self".to_owned(),
                    Some(true) => match self.sims.first() {
                        Some(sim) if self.sim_body => sim.clone(),
                        _ => "me".to_owned(),
                    },
                };
                (receiver, "refresh", vec![parts[1].to_owned()])
            }
            "remove_object" => {
                if args.is_empty() || args.len() > 2 {
                    return;
                }
                let Some(receiver) = ident(0) else {
                    return;
                };
                (
                    receiver,
                    "remove",
                    parts[1..].iter().map(|p| (*p).to_owned()).collect(),
                )
            }
            _ => return,
        };
        let text = format!("{receiver}.{method}({})", kept.join(", "));
        self.propose_method(name, *name_at, start, end, text);
    }

    /// Proposes the 1-arg `std::prelude` convenience verb (`animate(clip)`, `route_to(slot)`,
    /// `snap(slot)`) for zero-option builder chains (`Anim::new(clip).play()`,
    /// `Route::to(slot).run()`, `Snap::to(slot).run()`) when the prelude verb is not shadowed.
    pub(super) fn prefer_prelude_shorthand(&mut self, expr: &V2Expr) {
        if self.in_template {
            return;
        }
        let V2Expr::MethodCall {
            span: term_span,
            receiver,
            method,
            type_args: term_targs,
            args: term_args,
        } = expr
        else {
            return;
        };
        if !term_targs.is_empty() || !term_args.is_empty() {
            return;
        }
        let V2Expr::Call {
            span: ctor_open,
            callee,
            type_args: ctor_targs,
            args: ctor_args,
        } = receiver.as_ref()
        else {
            return;
        };
        if !ctor_targs.is_empty() || ctor_args.len() != 1 {
            return;
        }
        let V2Expr::Path(noun_span, segs) = callee.as_ref() else {
            return;
        };
        if segs.len() != 2 {
            return;
        }
        let (rule_name, verb) = match (segs[0].as_str(), segs[1].as_str(), method.as_str()) {
            ("Anim", "new", "play") => {
                // `std::prelude::animate(clip: i16)` accepts signed i16 (<= 32767).
                if matches!(ctor_args[0].value, V2Expr::Int(_, v) if v > 32767) {
                    return;
                }
                (PREFER_ANIMATE_SHORTHAND, "animate")
            }
            ("Route", "to", "run") => (PREFER_ROUTE_TO_SHORTHAND, "route_to"),
            ("Snap", "to", "run") => (PREFER_SNAP_SHORTHAND, "snap"),
            _ => return,
        };
        if self.user_fn(verb)
            || self.bound.contains(verb)
            || self.sim_bindings.contains(verb)
            || self.const_names.contains(verb)
        {
            return;
        }
        let src = self.source;
        let (Some(start), Some(ctor_lparen), Some(term_at)) = (
            self.offset(*noun_span),
            self.offset(*ctor_open),
            self.offset(*term_span),
        ) else {
            return;
        };
        let Some(ctor_end) = group_end(src, ctor_lparen) else {
            return;
        };
        // Find the `(` of `.play()` / `.run()` starting at `term_at`.
        let Some(rel_open) = src[term_at..].find('(') else {
            return;
        };
        let Some(end) = group_end(src, term_at + rel_open) else {
            return;
        };
        let arg_text = src[ctor_lparen + 1..ctor_end - 1].trim();
        let replacement = format!("{verb}({arg_text})");
        self.propose(
            rule_name,
            *noun_span,
            format!(
                "`{}::{}({arg_text}).{method}()` can be written as `{replacement}`",
                segs[0], segs[1]
            ),
            format!("write `{replacement}`; `std::prelude::{verb}` builds the same primitive"),
            replacement.clone(),
            vec![TextEdit {
                start,
                end,
                replacement,
            }],
            None,
        );
    }
}
