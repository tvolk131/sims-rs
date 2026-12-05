//! The raw-register quarantine: `raw_register` (a frame word, `.person[N]` / `.data[N]` index
//! or `#[pad4]` byte named outside `unsafe { }`) and `unused_unsafe` (an `unsafe { }` block
//! that names none). `direct_temp_access` and `raw_stack_obj`, the other two purity rules,
//! are reported by [`FileLinter::purity_access`]; all three are quiet inside `unsafe { }` and
//! `raw { }`.

use super::*;

/// The raw register or index `x` names, as the place a finding quotes: `temp[N]` / `temp`,
/// `local[N]`, `param[N]`, `stack_obj`, `<base>.person[N]` / `<base>.data[N]`. `bound` says
/// whether a name is bound in the body (a bound `temp`, `local` or `param` read bare is the
/// binding; indexed, `temp[N]` is always the register, and `local[N]` / `param[N]` are the
/// register unless the body binds the name).
pub(super) fn raw_register_place(
    x: &V2Expr,
    bound: &dyn Fn(&str) -> bool,
) -> Option<(&'static str, String)> {
    match x {
        V2Expr::Ident(_, n) if n == "stack_obj" => Some((RAW_STACK_OBJ, "stack_obj".to_owned())),
        V2Expr::Ident(_, n) if n == "temp" && !bound("temp") => {
            Some((DIRECT_TEMP_ACCESS, "temp".to_owned()))
        }
        V2Expr::Index { base, index, .. } => {
            let at = match index.as_ref() {
                V2Expr::Int(_, n) => n.to_string(),
                _ => "..".to_owned(),
            };
            match base.as_ref() {
                V2Expr::Ident(_, n) if n == "temp" => {
                    Some((DIRECT_TEMP_ACCESS, format!("temp[{at}]")))
                }
                V2Expr::Ident(_, n) if (n == "local" || n == "param") && !bound(n) => {
                    Some((RAW_REGISTER, format!("{n}[{at}]")))
                }
                V2Expr::Field { field, .. } if field == "person" || field == "data" => {
                    Some((RAW_REGISTER, format!(".{field}[{at}]")))
                }
                _ => None,
            }
        }
        _ => None,
    }
}

/// Whether `list` names a raw register, an indexed `.person` / `.data` word or a `#[pad4]`
/// byte anywhere (a nested `unsafe { }` included: the outer block is the one that covers it,
/// and the nested one is the `unused_unsafe` finding).
pub(super) fn names_raw_register(list: &[V2Stmt], bound: &dyn Fn(&str) -> bool) -> bool {
    list.iter().any(|s| {
        if let V2Stmt::Assign { pad4: Some(_), .. } = s {
            return true;
        }
        let mut found = false;
        for e in stmt_exprs(s) {
            walk_expr(e, &mut |x| found |= raw_register_place(x, bound).is_some());
        }
        found
            || stmt_blocks(s)
                .into_iter()
                .any(|b| names_raw_register(b, bound))
    })
}

impl FileLinter<'_> {
    /// `raw_register` for a `#[pad4(N)]` assignment outside `unsafe { }`: the attribute names
    /// a byte of the Expression node the statement builds.
    pub(super) fn pad4_outside_unsafe(&mut self, s: &V2Stmt) {
        if self.in_unsafe > 0 {
            return;
        }
        if let V2Stmt::Assign {
            span,
            pad4: Some(b),
            ..
        } = s
        {
            self.emit(
                RAW_REGISTER,
                *span,
                format!("`#[pad4({b:#04x})]` names a byte of the node this assignment builds"),
                Some("keep the assignment in an `unsafe { }` block, which says the tree must spell this node's bytes".to_owned()),
                None,
                None,
            );
        }
    }

    /// `unused_unsafe`: an `unsafe { }` block whose statements name no raw register (or one
    /// inside another `unsafe { }`, which already covers it). The fix drops `unsafe {` and its
    /// `}` when the block declares nothing whose scope it ends and runs no `defer` at its end:
    /// the statements lower as they did inside it (`--fix` keeps it where the bytes match).
    pub(super) fn unused_unsafe(&mut self, s: &V2Stmt) {
        let V2Stmt::Block {
            span,
            body,
            is_unsafe: true,
            ..
        } = s
        else {
            return;
        };
        let nested = self.in_unsafe > 0;
        let bound = |n: &str| self.bound.contains(n) || self.sim_bindings.contains(n);
        if !nested && names_raw_register(body, &bound) {
            return;
        }
        let message = if nested {
            "this `unsafe { }` block is inside another one".to_owned()
        } else {
            "this `unsafe { }` block names no raw register".to_owned()
        };
        let declares = body.iter().any(|s| {
            matches!(
                s,
                V2Stmt::Let { .. }
                    | V2Stmt::LetSome { .. }
                    | V2Stmt::LetUninit { .. }
                    | V2Stmt::Defer { .. }
            )
        }) || self.unsafe_binds_const(*span);
        let fix = (!declares).then(|| self.unwrap_unsafe_fix(*span)).flatten();
        let help = if declares {
            "the block ends the scope of what it declares (or runs a `defer` at its `}`): move those out, then drop `unsafe {` and its `}`".to_owned()
        } else {
            "drop `unsafe {` and its `}`; the statements build the same nodes unwrapped".to_owned()
        };
        self.emit_with_fix(UNUSED_UNSAFE, *span, message, Some(help), None, None, fix);
    }

    /// The token indices of the `{` and `}` of the `unsafe { }` block at `at`.
    fn unsafe_braces(&self, at: Span) -> Option<(usize, usize)> {
        let toks = self.tokens;
        let kw = self.token_at(at)?;
        if !matches!(&toks.get(kw)?.kind, TokenKind::Ident(w) if w == "unsafe") {
            return None;
        }
        let open = kw + 1;
        (toks.get(open)?.kind == TokenKind::LBrace).then_some(())?;
        Some((open, *self.brace_pairs.get(&open)?))
    }

    /// Whether the `unsafe { }` block at `at` binds a block `const` at its top level (taken to,
    /// when its braces are not found).
    fn unsafe_binds_const(&self, at: Span) -> bool {
        let Some((open, close)) = self.unsafe_braces(at) else {
            return true;
        };
        let mut depth = 0usize;
        self.tokens[open..close].iter().any(|t| {
            match &t.kind {
                TokenKind::LBrace => depth += 1,
                TokenKind::RBrace => depth -= 1,
                _ => {}
            }
            depth == 1 && matches!(&t.kind, TokenKind::Ident(w) if w == "const")
        })
    }

    /// Drops `unsafe {` and the block's `}`, each with its line when it stands alone on it
    /// (formatting re-indents the body).
    fn unwrap_unsafe_fix(&self, at: Span) -> Option<LintFix> {
        let (open, close) = self.unsafe_braces(at)?;
        let start = self.offset(at)?;
        let open_end = self.offset(self.tokens[open].span)? + 1;
        let close_at = self.offset(self.tokens[close].span)?;
        let head = self.source.get(start..open_end)?;
        if has_comment(head) {
            return None;
        }
        let src = self.source.as_bytes();
        // `start..end` widened to its whole line when only blanks share the line with it.
        let line_of = |start: usize, end: usize| {
            let mut s = start;
            while s > 0 && matches!(src[s - 1], b' ' | b'\t') {
                s -= 1;
            }
            let mut e = end;
            while e < src.len() && matches!(src[e], b' ' | b'\t' | b'\r') {
                e += 1;
            }
            if (s == 0 || src[s - 1] == b'\n') && e < src.len() && src[e] == b'\n' {
                (s, e + 1)
            } else {
                (start, end)
            }
        };
        let (a, b) = line_of(start, open_end);
        let (c, d) = line_of(close_at, close_at + 1);
        Some(LintFix {
            edits: vec![
                TextEdit {
                    start: a,
                    end: b,
                    replacement: String::new(),
                },
                TextEdit {
                    start: c,
                    end: d,
                    replacement: String::new(),
                },
            ],
            imports: Vec::new(),
            applicability: Applicability::MachineApplicable,
        })
    }
}

/// Whether statement `s` itself (its own expressions or `#[pad4]`, not its nested blocks)
/// names a raw register the lift quarantines: a temp, a frame word, or a `.person[N]` /
/// `.data[N]` index. The `stack_obj` cursor is left out: v3.0 Stage 2 reports it, and the
/// compiler-managed cursor is what retires it.
fn quarantined_here(s: &V2Stmt) -> bool {
    if let V2Stmt::Assign { pad4: Some(_), .. } = s {
        return true;
    }
    let mut found = false;
    for e in stmt_exprs(s) {
        walk_expr(e, &mut |x| {
            found |=
                raw_register_place(x, &|_| false).is_some_and(|(rule, _)| rule != RAW_STACK_OBJ);
        });
    }
    found
}

impl FileLinter<'_> {
    /// `quarantine_raw_registers`, the lift's own rule (proposed only in its mode): each
    /// tree's and hook's statements that name a raw register (see [`quarantined_here`]),
    /// run by run, inside `unsafe { }`. A statement whose own expressions name one is wrapped
    /// whole (see [`Self::quarantine_list`]); any other statement's nested blocks are searched. A `let` is never wrapped (the
    /// block would end its scope), nor a tail value, so a run stops at either. An `unsafe { }`
    /// block emits no node; one proposal per body, kept where the object builds the same
    /// bytes. A body that binds `temp`, `local` or `param` is left alone.
    pub(super) fn quarantine_raw_registers(&mut self, members: &[ObjectMember]) {
        let mut bodies: Vec<(Span, &[V2Stmt])> = Vec::new();
        for m in members {
            match m {
                ObjectMember::Tree(t) => bodies.push((t.span, &t.body)),
                ObjectMember::ImplObject(i) => {
                    bodies.extend(i.hooks.iter().map(|h| (h.span, h.body.as_slice())));
                }
                _ => {}
            }
        }
        for (span, body) in bodies {
            let mut binds = false;
            walk_stmts(body, &mut |s| {
                if matches!(
                    s,
                    V2Stmt::Let { .. }
                        | V2Stmt::LetSome { .. }
                        | V2Stmt::LetUninit { .. }
                        | V2Stmt::IfLetSome { tuple: Some(_), .. }
                ) {
                    binds |= s
                        .binding_names()
                        .any(|name| matches!(name.as_str(), "temp" | "local" | "param"));
                }
            });
            if binds {
                continue;
            }
            let mut edits = Vec::new();
            self.quarantine_list(body, &mut edits);
            if edits.is_empty() {
                continue;
            }
            let saved = self.stmt.take();
            self.propose(
                QUARANTINE_RAW_REGISTERS,
                span,
                "raw register access outside `unsafe { }`".to_owned(),
                "keep each run of statements that names a temp, a frame word or a `.person` / `.data` index in an `unsafe { }` block".to_owned(),
                String::new(),
                edits,
                None,
            );
            self.stmt = saved;
        }
    }

    /// The edits wrapping each run of `list`'s quarantined statements (and those nested in
    /// its other statements) in `unsafe { }`. A statement is wrapped whole when it names a
    /// raw register itself, an `if` counting the tests of its `else if` chain (the chain is
    /// one statement: `else unsafe { if .. }` does not parse); one that holds a tail value
    /// (the `if c { ..; false } else { .. }` ending a body) is not, as the block would end
    /// the value's statement, so its nested statements are searched instead.
    fn quarantine_list(&self, list: &[V2Stmt], edits: &mut Vec<TextEdit>) {
        let mut run: Option<(usize, usize)> = None;
        let close = |run: &mut Option<(usize, usize)>, edits: &mut Vec<TextEdit>| {
            if let Some((start, end)) = run.take() {
                edits.push(TextEdit {
                    start,
                    end: start,
                    replacement: "unsafe {\n".to_owned(),
                });
                edits.push(TextEdit {
                    start: end,
                    end,
                    replacement: "\n}".to_owned(),
                });
            }
        };
        for s in list {
            let is_let = matches!(
                s,
                V2Stmt::Let { .. } | V2Stmt::LetSome { .. } | V2Stmt::LetUninit { .. }
            );
            let here = !is_let && self.chain_quarantined_here(s);
            let range = (here && !self.holds_tail(s))
                .then(|| self.stmt_text_range(s))
                .flatten();
            match range {
                Some((start, end)) => {
                    run = Some(run.map_or((start, end), |(a, _)| (a, end)));
                }
                None => {
                    close(&mut run, edits);
                    if !is_let || !quarantined_here(s) {
                        for b in self.chain_blocks(s) {
                            self.quarantine_list(b, edits);
                        }
                    }
                }
            }
        }
        close(&mut run, edits);
    }

    /// The `if` / `if let` that `s`'s `else` holds when it is spelled `else if ..` (one
    /// statement with `s`, which only `s` can be wrapped around).
    fn else_if<'s>(&self, s: &'s V2Stmt) -> Option<&'s V2Stmt> {
        let (V2Stmt::If { else_body, .. } | V2Stmt::IfLetSome { else_body, .. }) = s else {
            return None;
        };
        let [inner @ (V2Stmt::If { .. } | V2Stmt::IfLetSome { .. })] = else_body.as_slice() else {
            return None;
        };
        let at = self.token_at(stmt_span(inner))?;
        let before = self.tokens.get(at.checked_sub(1)?)?;
        matches!(&before.kind, TokenKind::Ident(w) if w == "else").then_some(inner)
    }

    /// [`quarantined_here`] of `s` or of an `if` in its `else if` chain.
    fn chain_quarantined_here(&self, s: &V2Stmt) -> bool {
        quarantined_here(s)
            || self
                .else_if(s)
                .is_some_and(|i| self.chain_quarantined_here(i))
    }

    /// The statement lists nested in `s`, those of its `else if` chain's `if`s in place of
    /// the chain's `else` (whose one `if` is no statement of its own).
    fn chain_blocks<'s>(&self, s: &'s V2Stmt) -> Vec<&'s [V2Stmt]> {
        let Some(inner) = self.else_if(s) else {
            return stmt_blocks(s);
        };
        let mut out = match s {
            V2Stmt::If {
                cond, then_body, ..
            } => {
                let mut out = crate::v2::specialize::closure_bodies(cond);
                out.push(then_body.as_slice());
                out
            }
            V2Stmt::IfLetSome {
                init, then_body, ..
            } => {
                let mut out = crate::v2::specialize::closure_bodies(init);
                out.push(then_body.as_slice());
                out
            }
            _ => return stmt_blocks(s),
        };
        out.extend(self.chain_blocks(inner));
        out
    }

    /// Whether statement `s` ends in a tail value (an expression without `;` closing one of
    /// its blocks, or `s` itself), at any depth of its last statements.
    fn holds_tail(&self, s: &V2Stmt) -> bool {
        match s {
            V2Stmt::If { .. }
            | V2Stmt::IfLetSome { .. }
            | V2Stmt::Match { .. }
            | V2Stmt::Block { .. }
            | V2Stmt::WithLock { .. } => stmt_blocks(s)
                .into_iter()
                .any(|b| b.last().is_some_and(|l| self.holds_tail(l))),
            V2Stmt::Expr { .. } | V2Stmt::Return { .. } => self.stmt_text_range(s).is_none(),
            _ => false,
        }
    }

    /// The source range of statement `s` from its first token (an attribute before it
    /// included) through its `;` or closing `}`; `None` for a tail value (no `;`) or where the
    /// tokens are not found.
    fn stmt_text_range(&self, s: &V2Stmt) -> Option<(usize, usize)> {
        let toks = self.tokens;
        let mut first = self.token_at(stmt_span(s))?;
        // `'scan: while ..`: the label is the loop's.
        if first > 1
            && toks[first - 1].kind == TokenKind::Colon
            && matches!(toks[first - 2].kind, TokenKind::Label(_))
        {
            first -= 2;
        }
        // `#[pad4(N)] x = ..;`: the attribute is the statement's.
        while first > 0 && toks[first - 1].kind == TokenKind::RBracket {
            let open = (0..first - 1)
                .rev()
                .find(|&i| toks[i].kind == TokenKind::HashBracket)?;
            first = open;
        }
        // Only a block statement can end at its closing `}`; any other ends at its `;` (`x =
        // if c { 1 } else { 2 } + 3;` goes on past the `}`).
        let block_stmt = matches!(
            s,
            V2Stmt::IfLetSome { .. }
                | V2Stmt::WithLock { .. }
                | V2Stmt::Defer { .. }
                | V2Stmt::While { .. }
                | V2Stmt::ForEach { .. }
                | V2Stmt::Block { .. }
                | V2Stmt::If { .. }
                | V2Stmt::Match { .. }
        );
        let mut depth = 0i32;
        let mut i = self.token_at(stmt_span(s))?;
        let last = loop {
            let t = toks.get(i)?;
            match &t.kind {
                TokenKind::LParen
                | TokenKind::LBracket
                | TokenKind::LBrace
                | TokenKind::HashBracket => {
                    depth += 1;
                }
                TokenKind::RParen | TokenKind::RBracket => depth -= 1,
                TokenKind::RBrace => {
                    depth -= 1;
                    if depth < 0 {
                        // The enclosing block closed first: a tail value.
                        return None;
                    }
                    if depth == 0 && block_stmt {
                        match &toks.get(i + 1)?.kind {
                            TokenKind::Ident(w) if w == "else" => {}
                            TokenKind::Semicolon => break i + 1,
                            // A block statement used as a value (`if .. { } else { }.f()`)
                            // goes on.
                            TokenKind::Dot | TokenKind::Question => {}
                            _ => break i,
                        }
                    }
                }
                TokenKind::Semicolon if depth == 0 => break i,
                TokenKind::RawBlock(_) if depth == 0 => break i,
                _ => {}
            }
            i += 1;
        };
        let start = self.offset(toks[first].span)?;
        let end_tok = &toks[last];
        let end = self.offset(end_tok.span)? + token_len(&end_tok.kind)?;
        (start < end).then_some((start, end))
    }
}

/// The source length of a one-character punctuation token (`;`, `}`).
fn token_len(kind: &TokenKind) -> Option<usize> {
    matches!(kind, TokenKind::Semicolon | TokenKind::RBrace).then_some(1)
}
