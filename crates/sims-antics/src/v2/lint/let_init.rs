//! `needless_return`, `separate_let_init` and `frame_headroom`.

use super::*;

impl FileLinter<'_> {
    /// `needless_return`: a `return;` ending a void body (a `#[bhav] fn`, an `impl Object`
    /// hook or a helper), which falls off its end to the same exit. Proposed: it stands only
    /// where the file builds the same bytes without it. A plain `fn`'s is reported with a
    /// `MaybeIncorrect` fix, since it builds wherever it is inlined. Left alone:
    /// - a `no_trailing_return` or `empty` frame, where the build adds no return of its own;
    /// - a body with a `defer`, whose exits run the deferred code where they are written;
    /// - a `return;` right after a `raw { }` block (a body ending in one keeps its layout);
    /// - a template's body, which builds only in the objects that take it.
    pub(super) fn needless_return(&mut self, body: &[V2Stmt], frame: Option<&TreeFrame>) {
        if frame.is_some_and(|f| f.no_trailing_return || f.empty)
            || self.body_has_defer
            || self.in_template
        {
            return;
        }
        let Some(V2Stmt::Return {
            span, value: None, ..
        }) = body.last()
        else {
            return;
        };
        if body.len() >= 2 && matches!(body[body.len() - 2], V2Stmt::RawAir { .. }) {
            return;
        }
        let toks = self.tokens;
        let Some(ri) = self.token_at(*span) else {
            return;
        };
        if !matches!(toks.get(ri).map(|t| &t.kind), Some(TokenKind::Ident(k)) if k == "return")
            || toks.get(ri + 1).map(|t| &t.kind) != Some(&TokenKind::Semicolon)
            || !ri.checked_sub(1).is_some_and(|p| {
                matches!(
                    toks[p].kind,
                    TokenKind::Semicolon | TokenKind::RBrace | TokenKind::LBrace
                )
            })
        {
            return;
        }
        // From just past the token before (its `;` or `}`, one byte) through the `;`.
        let (Some(prev), Some(semi)) = (
            self.offset(toks[ri - 1].span),
            self.offset(toks[ri + 1].span),
        ) else {
            return;
        };
        let (start, end) = (prev + 1, semi + 1);
        if start >= end || self.source.get(semi..end) != Some(";") {
            return;
        }
        let edit = TextEdit {
            start,
            end,
            replacement: String::new(),
        };
        let message = "`return;` ends a void body, which ends here anyway".to_owned();
        let help = "remove the `return;`".to_owned();
        // A plain `fn` builds only where it is inlined, in this file or in any file that
        // imports it, so whether its bytes stay the same cannot be checked here: the edit is
        // offered, not applied.
        if self.unbuilt {
            let fix = (!has_comment(&self.source[start..end])).then(|| LintFix {
                edits: vec![edit],
                imports: Vec::new(),
                applicability: Applicability::MaybeIncorrect,
            });
            self.emit_with_fix(NEEDLESS_RETURN, *span, message, Some(help), None, None, fix);
            return;
        }
        let (stmt, flows, secondary) = (self.stmt, self.stmt_flows, self.secondary);
        (self.stmt, self.stmt_flows, self.secondary) = (Some(*span), false, false);
        self.propose(
            NEEDLESS_RETURN,
            *span,
            message,
            help,
            String::new(),
            vec![edit],
            None,
        );
        (self.stmt, self.stmt_flows, self.secondary) = (stmt, flows, secondary);
    }

    /// Whether `let x: ty = value;` builds what `let x: ty; x = value;` does: the values of
    /// [`separate_let_init_same_bytes`], and the whole builtin draw `random(n)?` with a plain
    /// range into an `i16` (both lower as `let x: i16;` and the statement
    /// `random(&mut x, n)?;`; the caller has checked that `n` does not read `x`).
    fn let_init_same_bytes(&self, ty: &V2Type, value: &V2Expr) -> bool {
        if separate_let_init_same_bytes(ty, value, self.object_tree) {
            return true;
        }
        // The whole draw `x = random(n)?;` into a `let`: `let x: i16 = random(n)?;` is the same
        // `let x;` and node. (The plain value `random(n)` draws into a fresh local, which a
        // `let` before it would move.)
        let V2Expr::Try { inner: call, .. } = value else {
            return false;
        };
        matches!(ty, V2Type::I16)
            && !self.user_fn("random")
            && !self.bound.contains("random")
            && matches!(call.as_ref(), V2Expr::Call { callee, type_args, args, .. }
                if is_ident(callee, "random")
                    && type_args.is_empty()
                    && matches!(args.as_slice(), [a] if crate::v2::ast::is_plain_random_range(&a.value, &|n| self.bound.contains(n))))
    }

    /// `separate_let_init`: `let [mut] x: T;` immediately followed by `x = expr;` where `expr`
    /// does not reference `x`.
    pub(super) fn separate_let_init(&mut self, list: &[V2Stmt], i: usize) {
        // A `#[param(N)]` binding takes no value: it names the caller's argument.
        let V2Stmt::LetUninit {
            span,
            name,
            ty,
            slot,
            param: None,
        } = &list[i]
        else {
            return;
        };
        let Some(V2Stmt::Assign {
            target,
            op: V2AssignOp::Set,
            value,
            pad4: None,
            ..
        }) = list.get(i + 1)
        else {
            return;
        };
        if !is_ident(target, name) {
            return;
        }
        // Do not fold if the RHS mentions `name` (self-read) or raw `local[..]` when pinned.
        if let_init_value_reads(value, &[name.as_str()], slot.is_some()) {
            return;
        }
        let applicability = if !self.unbuilt && self.let_init_same_bytes(ty, value) {
            Applicability::MachineApplicable
        } else {
            Applicability::MaybeIncorrect
        };
        let fix = self.separate_let_init_fix(*span, name, applicability);
        self.emit_with_fix(
            SEPARATE_LET_INIT,
            *span,
            format!("`let {name}: ...;` is immediately assigned on the next statement"),
            Some(format!(
                "combine the declaration and assignment into `let {name}: ... = ...;`"
            )),
            None,
            None,
            fix,
        );
    }

    /// `separate_let_init` over a run: `let a: T; let b: U; a = e1; b = e2;` (two or more
    /// declarations, then their assignments in declaration order) is `let a: T = e1; let b: U =
    /// e2;`. The run folds only when every declaration's assignment follows, in order; a value may
    /// read the declarations before its own (they hold their values by then), but not its own
    /// or a later one (which the fold would declare after it), nor raw `local[..]` when any of
    /// the run is pinned. Declarations keep their order, so each local keeps its slot.
    /// `MachineApplicable` when every folded value is one [`separate_let_init_same_bytes`]
    /// knows builds the same bytes either way (so none allocates a scratch local ahead of a
    /// later slot), in code built as itself; else `MaybeIncorrect`.
    pub(super) fn separate_let_run(&mut self, list: &[V2Stmt], i: usize) {
        if i > 0 && matches!(list[i - 1], V2Stmt::LetUninit { param: None, .. }) {
            return;
        }
        let decls: Vec<(&Span, &String, &V2Type, bool)> = list[i..]
            .iter()
            .map_while(|s| match s {
                V2Stmt::LetUninit {
                    span,
                    name,
                    ty,
                    slot,
                    param: None,
                } => Some((span, name, ty, slot.is_some())),
                _ => None,
            })
            .collect();
        let k = decls.len();
        if k < 2 {
            return;
        }
        let names: Vec<&str> = decls.iter().map(|d| d.1.as_str()).collect();
        if (1..k).any(|m| names[..m].contains(&names[m])) {
            return;
        }
        let pinned = decls.iter().any(|d| d.3);
        let mut values: Vec<(&Span, &V2Expr)> = Vec::new();
        for (m, name) in names.iter().enumerate() {
            let Some(V2Stmt::Assign {
                span,
                target,
                op: V2AssignOp::Set,
                value,
                pad4: None,
            }) = list.get(i + k + m)
            else {
                break;
            };
            if !is_ident(target, name) || let_init_value_reads(value, &names[m..], pinned) {
                break;
            }
            values.push((span, value));
        }
        // Only a whole run folds: folding a prefix leaves the rest declared ahead of what
        // follows, where they can start a new run, and `lint --fix` would fold one more on
        // every pass.
        let j = values.len();
        if j < k {
            return;
        }
        // A plain `fn` builds only where it is inlined, in this file or another, so its bytes
        // cannot be checked here.
        let same = !self.unbuilt
            && values
                .iter()
                .zip(&decls)
                .all(|((_, v), d)| self.let_init_same_bytes(d.2, v));
        let applicability = if same {
            Applicability::MachineApplicable
        } else {
            Applicability::MaybeIncorrect
        };
        let fix = self.separate_let_run_fix(&decls, &values, applicability);
        let shown: Vec<String> = names[..j].iter().map(|n| format!("`{n}`")).collect();
        self.emit_with_fix(
            SEPARATE_LET_INIT,
            *decls[0].0,
            format!(
                "{} are declared together, then assigned in order on the next statements",
                shown.join(", ")
            ),
            Some("give each declaration its value: `let a: T = e1; let b: U = e2;`".to_owned()),
            None,
            None,
            fix,
        );
    }

    /// The one edit of [`Self::separate_let_run`]: from the first declaration's `;` through
    /// the last folded assignment's `;`, each folded declaration's `;` becomes `= value;` (the
    /// value's own text) and the assignments go.
    fn separate_let_run_fix(
        &self,
        decls: &[(&Span, &String, &V2Type, bool)],
        values: &[(&Span, &V2Expr)],
        applicability: Applicability,
    ) -> Option<LintFix> {
        let toks = self.tokens;
        // Each declaration's `;`.
        let mut semis = Vec::with_capacity(decls.len());
        for d in decls {
            let at = self.token_at(*d.0)?;
            let k = toks[at..].iter().position(|t| {
                matches!(
                    t.kind,
                    TokenKind::Semicolon | TokenKind::LBrace | TokenKind::RBrace | TokenKind::Eof
                )
            })? + at;
            if toks[k].kind != TokenKind::Semicolon {
                return None;
            }
            semis.push(self.offset(toks[k].span)?);
        }
        // Each assignment's value text: after its `=`, up to its `;` at depth 0.
        let mut texts = Vec::with_capacity(values.len());
        let mut end = 0;
        for ((span, _), d) in values.iter().zip(decls) {
            let at = self.token_at(**span)?;
            if !matches!(&toks.get(at)?.kind, TokenKind::Ident(n) if n == d.1)
                || toks.get(at + 1)?.kind != TokenKind::Assign
            {
                return None;
            }
            let mut depth = 0i32;
            let mut semi = None;
            for (k, t) in toks.iter().enumerate().skip(at + 2) {
                match t.kind {
                    TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace => depth += 1,
                    TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace => depth -= 1,
                    TokenKind::Semicolon if depth == 0 => {
                        semi = Some(k);
                        break;
                    }
                    TokenKind::Eof => return None,
                    _ => {}
                }
                if depth < 0 {
                    return None;
                }
            }
            let semi = self.offset(toks[semi?].span)?;
            let eq = self.offset(toks[at + 1].span)?;
            texts.push(self.source.get(eq + 1..semi)?.trim().to_owned());
            end = semi + 1;
        }
        let start = semis[0];
        let range = self.source.get(start..end)?;
        if has_comment(range) || texts.iter().any(String::is_empty) {
            return None;
        }
        let mut replacement = String::new();
        for (m, &semi) in semis.iter().enumerate() {
            match texts.get(m) {
                Some(t) => {
                    replacement.push_str(" = ");
                    replacement.push_str(t);
                    replacement.push(';');
                }
                None => replacement.push(';'),
            }
            if let Some(&next) = semis.get(m + 1) {
                replacement.push_str(self.source.get(semi + 1..next)?);
            }
        }
        Some(LintFix {
            edits: vec![TextEdit {
                start,
                end,
                replacement,
            }],
            imports: Vec::new(),
            applicability,
        })
    }

    fn separate_let_init_fix(
        &self,
        let_span: Span,
        name: &str,
        applicability: Applicability,
    ) -> Option<LintFix> {
        let toks = self.tokens;
        let let_idx = self.token_at(let_span)?;
        let mut semi_idx = None;
        for (k, t) in toks.iter().enumerate().skip(let_idx) {
            match t.kind {
                TokenKind::Semicolon => {
                    semi_idx = Some(k);
                    break;
                }
                TokenKind::LBrace | TokenKind::RBrace | TokenKind::Eof => return None,
                _ => {}
            }
        }
        let semi_idx = semi_idx?;
        if !matches!(toks.get(semi_idx + 1).map(|t| &t.kind), Some(TokenKind::Ident(n)) if n == name)
            || toks.get(semi_idx + 2).map(|t| &t.kind) != Some(&TokenKind::Assign)
        {
            return None;
        }
        let start = self.offset(toks[semi_idx].span)?;
        let eq_off = self.offset(toks[semi_idx + 2].span)?;
        let end = eq_off + 1;
        if self.source.get(start..start + 1) != Some(";")
            || self.source.get(eq_off..end) != Some("=")
            || start >= end
            || self.source.get(start..end).is_none_or(has_comment)
        {
            return None;
        }
        Some(LintFix {
            edits: vec![TextEdit {
                start,
                end,
                replacement: " =".to_owned(),
            }],
            imports: Vec::new(),
            applicability,
        })
    }

    /// `frame_headroom`: compiles the file (with its pack, when it has one) and checks
    /// every tree's node and local counts.
    pub(super) fn frame_headroom(
        &mut self,
        ast: &V2File,
        objects: Option<&[crate::compile::CompiledObject]>,
    ) {
        let Some(objects) = objects else {
            return;
        };
        // Per source object: its span, and the spans of its members that become trees, by
        // pinned id and by label (labels repeat across objects).
        struct Spans {
            name: String,
            span: Span,
            by_id: BTreeMap<u16, Span>,
            /// `None` for a label two members share.
            by_label: BTreeMap<String, Option<Span>>,
        }
        let mut sources = Vec::new();
        for item in &ast.items {
            let V2Item::Object(o) = item else {
                continue;
            };
            let mut spans = Spans {
                name: o.name.clone(),
                span: o.span,
                by_id: BTreeMap::new(),
                by_label: BTreeMap::new(),
            };
            // Like the lowering, the last pinned `init` / `main` block's pin is the one the
            // lifecycle tree takes; an earlier, superseded pin names no tree of its own.
            let mut lifecycle_pins: [Option<(u16, Span)>; 2] = [None, None];
            for m in &o.members {
                match m {
                    ObjectMember::Tree(t) => {
                        if let Some(id) = t.pinned_id {
                            spans.by_id.insert(id, t.span);
                        }
                        spans
                            .by_label
                            .entry(t.label.clone())
                            .and_modify(|s| *s = None)
                            .or_insert(Some(t.span));
                    }
                    ObjectMember::Interaction(i) => {
                        if let Some(id) = i.pinned_id {
                            spans.by_id.insert(id, i.span);
                        }
                        spans
                            .by_label
                            .entry(i.label.clone())
                            .and_modify(|s| *s = None)
                            .or_insert(Some(i.span));
                    }
                    ObjectMember::ImplObject(imp) => {
                        for b in &imp.hooks {
                            let (slot, label) = match b.kind {
                                crate::v2::ast::LifecycleKind::Init => (0, "init"),
                                crate::v2::ast::LifecycleKind::Run => (1, "main"),
                                _ => continue,
                            };
                            if let Some(id) = b.pinned_id {
                                lifecycle_pins[slot] = Some((id, b.span));
                            }
                            spans
                                .by_label
                                .entry(label.to_owned())
                                .and_modify(|s| *s = None)
                                .or_insert(Some(b.span));
                        }
                    }
                    _ => continue,
                }
            }
            for (id, span) in lifecycle_pins.into_iter().flatten() {
                spans.by_id.entry(id).or_insert(span);
            }
            sources.push(spans);
        }
        let single = sources.len() == 1 && objects.len() == 1;
        for obj in objects {
            // An object the file does not declare (from elsewhere in its pack) is not
            // this file's to report.
            let Some(source) = sources
                .iter()
                .find(|s| s.name == obj.name)
                .or_else(|| sources.first().filter(|_| single))
            else {
                continue;
            };
            for b in obj.behaviors.values() {
                let nodes = b.instructions.len();
                let at = source
                    .by_id
                    .get(&b.id)
                    .copied()
                    .or_else(|| source.by_label.get(&b.label).copied().flatten())
                    .unwrap_or(source.span);
                if nodes > FRAME_NODE_WARN {
                    self.emit(
                        FRAME_HEADROOM,
                        at,
                        format!(
                            "tree {} \"{}\" compiles to {nodes} nodes; a tree holds at most {}",
                            b.id,
                            b.label,
                            crate::lower::MAX_BHAV_NODES
                        ),
                        Some(
                            "split it: move a self-contained part into its own `#[bhav] fn`"
                                .to_owned(),
                        ),
                        None,
                        None,
                    );
                }
                if b.locals > FRAME_LOCAL_WARN {
                    let frame = self.frames.as_ref().and_then(|f| {
                        f.get(&obj.name)
                            .or_else(|| f.values().next().filter(|_| single))?
                            .iter()
                            .find(|f| f.id == b.id)
                    });
                    let culprits = frame.and_then(local_culprits);
                    self.emit(
                        FRAME_HEADROOM,
                        at,
                        match &culprits {
                            Some(c) => format!(
                                "tree {} \"{}\" uses {} locals: {c}",
                                b.id, b.label, b.locals
                            ),
                            None => format!("tree {} \"{}\" uses {} locals", b.id, b.label, b.locals),
                        },
                        Some("reuse locals across disjoint parts, call a `#[bhav] fn` instead of inlining a plain `fn` many times (each inlined call gets its own locals), or split the tree".to_owned()),
                        None,
                        None,
                    );
                }
            }
        }
    }
}
