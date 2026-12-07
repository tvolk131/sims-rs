//! `if_same_then_else`, `constant_slot_param`, `needless_if` and `always_returns_const`.

use super::*;

impl FileLinter<'_> {
    /// `if_same_then_else`: `if c { A } else { A }`, both blocks the same tokens (an `else if`
    /// tail is checked as its own `if`). Advisory, with no fix: the condition still runs, and
    /// dropping its test changes the tree. A behavioral lift is offered the collapse to `A` as
    /// a candidate ([`lint_v2_behavioral_idioms`]) only where the condition is pure (no call,
    /// no division, nothing that writes) and `A` binds no name at its top level (which would
    /// then reach the statements after it); it keeps one only where its proof shows the tree
    /// unchanged.
    pub(super) fn if_same_then_else(&mut self, s: &V2Stmt) {
        let V2Stmt::If {
            span,
            cond,
            then_body,
            else_body,
        } = s
        else {
            return;
        };
        let toks = self.tokens;
        let Some(at) = self.token_at(*span) else {
            return;
        };
        if !matches!(&toks[at].kind, TokenKind::Ident(k) if k == "if") {
            return;
        }
        // The `then` block's `{`: the first at parenthesis depth 0 after `if`. A condition
        // with a block of its own (`if if c { .. } else { .. } { .. }`, a `match`, a `loop`)
        // is not scanned, since its first `{` is not the branch's.
        let mut depth = 0i32;
        let mut open = None;
        for (k, t) in toks.iter().enumerate().skip(at + 1) {
            match &t.kind {
                TokenKind::LParen | TokenKind::LBracket => depth += 1,
                TokenKind::RParen | TokenKind::RBracket => depth -= 1,
                TokenKind::LBrace if depth == 0 => {
                    open = Some(k);
                    break;
                }
                TokenKind::Ident(w) if matches!(w.as_str(), "if" | "match" | "loop") => return,
                TokenKind::Semicolon | TokenKind::Eof => return,
                _ => {}
            }
        }
        let Some(open) = open else {
            return;
        };
        let Some(&close) = self.brace_pairs.get(&open) else {
            return;
        };
        let else_open = close + 2;
        if !matches!(toks.get(close + 1).map(|t| &t.kind), Some(TokenKind::Ident(k)) if k == "else")
            || toks.get(else_open).map(|t| &t.kind) != Some(&TokenKind::LBrace)
        {
            return;
        }
        let Some(&else_close) = self.brace_pairs.get(&else_open) else {
            return;
        };
        let kinds = |a: usize, b: usize| toks[a + 1..b].iter().map(|t| &t.kind);
        if !kinds(open, close).eq(kinds(else_open, else_close)) {
            return;
        }
        let pure = if_cond_is_pure(cond, self.object_tree);
        // A call alone (`f(..)`, `!f(..)`) still runs as `let _ = f(..);`.
        let call = match cond {
            V2Expr::Unary {
                op: V2UnaryOp::Not,
                inner,
                ..
            } => inner.as_ref(),
            other => other,
        };
        // The test's text, from just after `if` (and any `!`) to the `{`: a method call's span
        // starts at its `.`, so the receiver is taken from the source.
        let call = matches!(call, V2Expr::Call { .. } | V2Expr::MethodCall { .. })
            .then(|| self.offset(*span).zip(self.offset(toks[open].span)))
            .flatten()
            .and_then(|(a, b)| self.source.get(a..b))
            .and_then(|t| t.strip_prefix("if"))
            .map(|t| t.trim_start().trim_start_matches('!').trim());
        self.emit(
            IF_SAME_THEN_ELSE,
            *span,
            "both branches of this `if` are the same".to_owned(),
            Some(if pure {
                "write the branch once, without the `if`".to_owned()
            } else if let Some(call) = call {
                format!("run the call for its effects, then write the branch once: `let _ = {call};` and the branch")
            } else {
                "write the branch once after the condition's effects; the condition may have effects of its own or fault, so it must still run".to_owned()
            }),
            None,
            None,
        );
        // The behavioral candidate: `A` in place of the whole statement.
        let binds = then_body.iter().any(|s| {
            matches!(
                s,
                V2Stmt::Let { .. } | V2Stmt::LetUninit { .. } | V2Stmt::LetSome { .. }
            )
        });
        // An `else if` tail has no statement of its own to replace: `else A` is not Rust.
        let else_tail = at
            .checked_sub(1)
            .is_some_and(|p| matches!(&toks[p].kind, TokenKind::Ident(k) if k == "else"));
        if !pure || binds || else_tail || then_body.len() != else_body.len() {
            return;
        }
        let (Some(start), Some(inner_start), Some(inner_end), Some(end)) = (
            self.offset(toks[at].span),
            self.offset(toks[open].span),
            self.offset(toks[close].span),
            self.offset(toks[else_close].span),
        ) else {
            return;
        };
        let (Some(whole), Some(inner)) = (
            self.source.get(start..end + 1),
            self.source.get(inner_start + 1..inner_end),
        ) else {
            return;
        };
        if has_comment(whole) {
            return;
        }
        // Twin `return;` branches ending a void body: the body falls off its end to the
        // same exit, so the whole statement goes, from the end of the one before it.
        let edit = if inner.trim() == "return;"
            && Some(*span) == self.void_tail
            && !self.body_has_defer
            && !self.in_template
        {
            let Some(prev) = at.checked_sub(1).and_then(|p| self.offset(toks[p].span)) else {
                return;
            };
            TextEdit {
                start: prev + 1,
                end: end + 1,
                replacement: String::new(),
            }
        } else {
            TextEdit {
                start,
                end: end + 1,
                replacement: inner.trim().to_owned(),
            }
        };
        self.behavioral.push(LintDiagnostic {
            rule: IF_SAME_THEN_ELSE,
            severity: Severity::Warning,
            file: self.file.to_owned(),
            line: span.line,
            column: span.column,
            message: "both branches of this `if` are the same".to_owned(),
            help: Some("write the branch once, without the `if`".to_owned()),
            suggestion: None,
            note: None,
            fix: Some(LintFix {
                edits: vec![edit],
                imports: Vec::new(),
                // Drops the test node: a candidate only, kept where the lift's proof holds.
                applicability: Applicability::MaybeIncorrect,
            }),
        });
    }

    /// `constant_slot_param`: a slot-parameter use (`Route::to_param(i)`, `Snap::to_param(i)`,
    /// or `to(x)` of an argument word) that only `param[i] = K;` reaches
    /// ([`sims_antics::v2::slot_params::constant_slot_params`]), which names slot `K` as
    /// `Route::to(K)` / `Snap::to(K)` does. Advisory, with no fix: the literal slot is
    /// another operand mode, so the tree changes. A behavioral lift is offered each word's
    /// uses as one candidate, with the word's `param[i] = K;` writes gone when nothing else
    /// reads it (no other read, no `raw { }`, no dialog or action string, whose text may name
    /// it as `$Param:i`), and keeps it only where its proof shows the tree unchanged.
    pub(super) fn constant_slot_param(
        &mut self,
        params: &[sims_antics::v2::ast::AbiParam],
        body: &[V2Stmt],
    ) {
        use sims_antics::v2::ast::AbiParamSlot;
        // An imported template may bring routing slots (which win over a parameter's name in
        // `to(name)`) and members this file does not show: not followed.
        if self.foreign_uses {
            return;
        }
        let mut names = BTreeMap::new();
        let mut word = 0i64;
        for p in params {
            if p.slot == AbiParamSlot::Positional {
                // `to(name)` of a routing slot's name is the slot, as in the compiler.
                if p.ty == V2Type::I16 && !self.slot_names.contains(&p.name) {
                    names.insert(p.name.clone(), word);
                }
                word += 1;
            }
        }
        // A call that may run an inline helper in this frame, which may read or write any
        // argument word. A tree, an `extern mod` tree or a `std` call runs in a frame of its own
        // (or is one of the word-0 writers the analysis knows).
        let helpers = self.inline_helpers.clone();
        let externs = self.extern_mods.clone();
        let is_helper = |n: &str| helpers.as_ref().is_none_or(|h| h.contains(n));
        let user_call = |x: &V2Expr| match x {
            // On any receiver: a helper inlines into this frame whatever object it acts on.
            // (A file importing from a non-`std` module, whose templates may bring members it
            // does not show, is not linted.)
            V2Expr::MethodCall { method, .. } => is_helper(method),
            V2Expr::Call { callee, .. } => match callee.as_ref() {
                V2Expr::Ident(_, n) => is_helper(n),
                V2Expr::Path(_, p) => p.first().is_some_and(|m| {
                    m != "std"
                        && !externs.contains(m)
                        && m.starts_with(|c: char| c.is_ascii_lowercase())
                }),
                _ => false,
            },
            _ => false,
        };
        for fold in sims_antics::v2::slot_params::constant_slot_params(
            body,
            &names,
            &self.slot_names,
            &user_call,
        ) {
            let mut edits = Vec::new();
            let mut whole = true;
            for &(span, k) in &fold.sites {
                self.emit(
                    CONSTANT_SLOT_PARAM,
                    span,
                    format!(
                        "this slot parameter reads argument word {}, which holds {k} on every path here",
                        fold.word
                    ),
                    Some(format!("name the slot itself: `to({k})`")),
                    None,
                    None,
                );
                match self.slot_call_edit(span, k) {
                    Some(e) => edits.push(e),
                    None => whole = false,
                }
            }
            if !whole || edits.is_empty() {
                continue;
            }
            let drops: Option<Vec<TextEdit>> = fold
                .drop_writes
                .iter()
                .map(|&s| self.statement_deletion(s))
                .collect();
            edits.extend(drops.unwrap_or_default());
            let Some(&(first, _)) = fold.sites.first() else {
                continue;
            };
            self.behavioral.push(LintDiagnostic {
                rule: CONSTANT_SLOT_PARAM,
                severity: Severity::Warning,
                file: self.file.to_owned(),
                line: first.line,
                column: first.column,
                message: format!(
                    "slot parameters reading argument word {} name a constant slot",
                    fold.word
                ),
                help: Some("name each slot itself".to_owned()),
                suggestion: None,
                note: None,
                fix: Some(LintFix {
                    edits,
                    imports: Vec::new(),
                    // Another operand mode: a candidate only, kept where the lift's proof holds.
                    applicability: Applicability::MaybeIncorrect,
                }),
            });
        }
    }

    /// `to_param(..)` / `to(..)` of the `Route::` / `Snap::` call at `span`, written `to(k)`.
    fn slot_call_edit(&self, span: Span, k: i64) -> Option<TextEdit> {
        let toks = self.tokens;
        // The call's span is its `(` (or, in some spellings, its path's first word).
        let mut at = self.token_at(span)?;
        if toks[at].kind == TokenKind::LParen {
            at = at.checked_sub(3)?;
        }
        if toks.get(at + 1).map(|t| &t.kind) != Some(&TokenKind::ColonColon)
            || toks.get(at + 3).map(|t| &t.kind) != Some(&TokenKind::LParen)
        {
            return None;
        }
        let mut depth = 0usize;
        let close = (at + 3..toks.len()).find(|&j| match toks[j].kind {
            TokenKind::LParen => {
                depth += 1;
                false
            }
            TokenKind::RParen => {
                depth -= 1;
                depth == 0
            }
            _ => false,
        })?;
        let start = self.offset(toks[at + 2].span)?;
        let end = self.offset(toks[close].span)? + 1;
        if self.source.get(start..end).is_none_or(has_comment) {
            return None;
        }
        Some(TextEdit {
            start,
            end,
            replacement: format!("to({k})"),
        })
    }

    /// The statement at `span` (an assignment, to its `;`) deleted from the end of the `{`, `}`
    /// or `;` before it; `None` when another token or a comment comes between.
    fn statement_deletion(&self, span: Span) -> Option<TextEdit> {
        let toks = self.tokens;
        let at = self.token_at(span)?;
        let prev = at.checked_sub(1)?;
        if !matches!(
            toks[prev].kind,
            TokenKind::LBrace | TokenKind::RBrace | TokenKind::Semicolon
        ) {
            return None;
        }
        let mut depth = 0i32;
        let semi = (at..toks.len()).find(|&j| match toks[j].kind {
            TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace => {
                depth += 1;
                false
            }
            TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace => {
                depth -= 1;
                false
            }
            TokenKind::Semicolon => depth == 0,
            _ => false,
        })?;
        let start = self.offset(toks[prev].span)? + 1;
        let end = self.offset(toks[semi].span)? + 1;
        if self.source.get(start..end).is_none_or(has_comment) {
            return None;
        }
        Some(TextEdit {
            start,
            end,
            replacement: String::new(),
        })
    }

    /// `needless_if`: `if c {}` with no `else`, whose test has no effect and cannot fault
    /// (the [`if_cond_is_pure`] tests `if_same_then_else` collapses). Advisory, with no fix:
    /// the test is a node of the tree, so dropping it changes the tree. A behavioral lift is
    /// offered the deletion as a candidate ([`lint_v2_behavioral_idioms`]) and keeps one only
    /// where its proof shows the tree unchanged. (An `if f(..) {}` whose test is a call
    /// still runs it: the lift writes it `let _ = f(..);`.)
    pub(super) fn needless_if(&mut self, s: &V2Stmt) {
        let V2Stmt::If {
            span,
            cond,
            then_body,
            else_body,
        } = s
        else {
            return;
        };
        if !then_body.is_empty()
            || !else_body.is_empty()
            || !if_cond_is_pure(cond, self.object_tree)
        {
            return;
        }
        let toks = self.tokens;
        let Some(at) = self.token_at(*span) else {
            return;
        };
        if !matches!(&toks[at].kind, TokenKind::Ident(k) if k == "if") {
            return;
        }
        // The `{}`: the first `{` at depth 0 after `if`, then its `}`, with no `else`.
        let mut depth = 0i32;
        let mut open = None;
        for (k, t) in toks.iter().enumerate().skip(at + 1) {
            match &t.kind {
                TokenKind::LParen | TokenKind::LBracket => depth += 1,
                TokenKind::RParen | TokenKind::RBracket => depth -= 1,
                TokenKind::LBrace if depth == 0 => {
                    open = Some(k);
                    break;
                }
                TokenKind::Semicolon | TokenKind::Eof => return,
                _ => {}
            }
        }
        let Some(open) = open else {
            return;
        };
        if toks.get(open + 1).map(|t| &t.kind) != Some(&TokenKind::RBrace)
            || matches!(toks.get(open + 2).map(|t| &t.kind), Some(TokenKind::Ident(k)) if k == "else")
        {
            return;
        }
        self.emit(
            NEEDLESS_IF,
            *span,
            "this `if` has an empty body and no `else`, and its test has no effect".to_owned(),
            Some("remove the statement".to_owned()),
            None,
            None,
        );
        // The behavioral candidate: the statement gone, from the end of the `{`, `}` or `;`
        // before it (not the `else` of an `else if`, which has no statement of its own).
        let Some(prev) = at.checked_sub(1) else {
            return;
        };
        if !matches!(
            &toks[prev].kind,
            TokenKind::LBrace | TokenKind::RBrace | TokenKind::Semicolon
        ) {
            return;
        }
        let (Some(from), Some(start), Some(end)) = (
            self.offset(toks[prev].span),
            self.offset(toks[at].span),
            self.offset(toks[open + 1].span),
        ) else {
            return;
        };
        let from = from + 1;
        let Some(gap) = self.source.get(from..start) else {
            return;
        };
        if has_comment(gap) || self.source.get(start..=end).is_none_or(has_comment) {
            return;
        }
        self.behavioral.push(LintDiagnostic {
            rule: NEEDLESS_IF,
            severity: Severity::Warning,
            file: self.file.to_owned(),
            line: span.line,
            column: span.column,
            message: "this `if` has an empty body and no `else`, and its test has no effect"
                .to_owned(),
            help: Some("remove the statement".to_owned()),
            suggestion: None,
            note: None,
            fix: Some(LintFix {
                edits: vec![TextEdit {
                    start: from,
                    end: end + 1,
                    replacement: String::new(),
                }],
                imports: Vec::new(),
                // Drops the test node: a candidate only, kept where the lift's proof holds.
                applicability: Applicability::MaybeIncorrect,
            }),
        });
    }

    /// `always_returns_const`: a private `-> bool` tree or helper whose every exit is `return
    /// true;` (or every exit `return false;`), with no `?`, `panic!()`, `raw { }` or other
    /// value that could exit otherwise ([`const_bool_exits`]), which the file calls and names
    /// no other way ([`Self::only_called`]). Advisory, with no fix: whether the tree is closed
    /// (no other object's interaction, callback or name table runs it) is not in the source.
    /// A behavioral lift makes a closed always-`true` tree a void `fn` where its proof holds
    /// ([`void_helper_candidates`]).
    pub(super) fn always_returns_const(
        &mut self,
        name: &str,
        at: Span,
        body: &[V2Stmt],
        frame: Option<&TreeFrame>,
    ) {
        if frame.is_some_and(|f| f.no_trailing_return || f.empty) || !self.only_called(name) {
            return;
        }
        let Some(value) = const_bool_exits(body) else {
            return;
        };
        self.emit(
            ALWAYS_RETURNS_CONST,
            at,
            format!("`{name}` returns `{value}` on every exit"),
            Some(if value {
                format!(
                    "where nothing but this object's code runs `{name}`, it can be a void `fn` (no `-> bool`, no `?` at its calls)"
                )
            } else {
                format!("every caller of `{name}` sees `false`")
            }),
            None,
            None,
        );
    }

    /// Whether the file names `name` at least once outside its `fn` line, and only as a
    /// call's callee (`name(..)` or `self.name(..)`): never as an interaction's, a hook's or an attribute's
    /// tree, nor in a `raw { }` block. A tree nothing in the file calls may be the engine's,
    /// so `always_returns_const` leaves it alone.
    fn only_called(&self, name: &str) -> bool {
        let toks = self.tokens;
        let mut calls = 0usize;
        for (k, t) in toks.iter().enumerate() {
            match &t.kind {
                TokenKind::RawBlock(code)
                    if code
                        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                        .any(|w| w == name) =>
                {
                    return false;
                }
                TokenKind::Ident(n) if n == name => {
                    let prev = k.checked_sub(1).map(|p| &toks[p].kind);
                    if matches!(prev, Some(TokenKind::Ident(w)) if w == "fn") {
                        continue;
                    }
                    let self_call = matches!(prev, Some(TokenKind::Dot))
                        && k >= 2
                        && matches!(&toks[k - 2].kind, TokenKind::Ident(w) if w == "self");
                    if (matches!(prev, Some(TokenKind::Dot | TokenKind::ColonColon)) && !self_call)
                        || toks.get(k + 1).map(|t| &t.kind) != Some(&TokenKind::LParen)
                    {
                        return false;
                    }
                    calls += 1;
                }
                _ => {}
            }
        }
        calls > 0
    }
}
