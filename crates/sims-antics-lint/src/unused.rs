//! Unreachable code, unused labels and unused `let`s, and their unwrap trials.

use super::*;
use sims_antics::v2::temp_args::is_call_with_temps;

impl FileLinter<'_> {
    /// `unreachable_code`: the first statement of `list` after one that always leaves it.
    /// Not in a body whose raw code has an explicit edge (`-> true: @a` / `there` / `2`):
    /// it may jump to any later statement. Not when a `raw { }` block from there on defines
    /// an `.air` label, and not for a lone `return` closing the list
    /// after an `if` / `match` whose every branch leaves (a trailing return written for the
    /// reader).
    pub(super) fn unreachable_code(&mut self, list: &[V2Stmt]) {
        if self.raw_edges {
            return;
        }
        let Some(i) = list.iter().position(stmt_leaves) else {
            return;
        };
        let Some(next) = list.get(i + 1) else {
            return;
        };
        let direct = matches!(
            list[i],
            V2Stmt::Return { .. }
                | V2Stmt::ReturnError { .. }
                | V2Stmt::Break { .. }
                | V2Stmt::Continue { .. }
        );
        if !direct && i + 2 == list.len() && matches!(next, V2Stmt::Return { .. }) {
            return;
        }
        let mut labelled = false;
        walk_stmts(&list[i + 1..], &mut |s| {
            if let V2Stmt::RawAir { code, .. } = s {
                labelled |= raw_defines_label(code);
            }
        });
        if labelled {
            return;
        }
        let what = match &list[i] {
            V2Stmt::Return { .. } => "`return`",
            V2Stmt::ReturnError { via, .. } => match via {
                ErrorExit::Assert => "`assert!(false)`",
                _ => "`panic!()`",
            },
            V2Stmt::Break { .. } => "`break`",
            V2Stmt::Continue { .. } => "`continue`",
            V2Stmt::If { .. } => "every branch of the `if`",
            V2Stmt::IfLetSome { .. } => "every branch of the `if let`",
            V2Stmt::Block { .. } => "every path through the labelled block",
            _ => "every arm of the `match`",
        };
        let at = stmt_span(&list[i]);
        self.emit(
            UNREACHABLE_CODE,
            stmt_span(next),
            "unreachable code: nothing can run this statement".to_owned(),
            Some(
                "remove it, or move it before the statement that leaves; the build drops it"
                    .to_owned(),
            ),
            None,
            Some(format!(
                "{what} on line {} always leaves this block",
                at.line
            )),
        );
    }

    /// `unused_label`: a loop or block label that no `break 'l;` / `continue 'l;` in it
    /// names. Such a label builds nothing (#532), so dropping it from a loop changes no byte.
    /// v2 has no unlabelled block statement: an unused block label goes with its braces. The
    /// help proposes that only when the block declares nothing whose scope it ends and the
    /// unwrapped file builds the same bytes ([`unwrap_proofs`]).
    pub(super) fn unused_label(&mut self, s: &V2Stmt) {
        let (label, body, keyword): (&str, &[V2Stmt], Option<Span>) = match s {
            V2Stmt::Block {
                label,
                body,
                is_unsafe: false,
                ..
            } => (label, body, None),
            // A `for` loop's `else` block cannot name the loop (#532 refuses a jump there).
            V2Stmt::While {
                label: Some(label),
                body,
                span,
                ..
            }
            | V2Stmt::ForEach {
                label: Some(label),
                body,
                span,
                ..
            } => (label, body, Some(*span)),
            _ => return,
        };
        if jumps_to(body, label) {
            return;
        }
        let toks = self.tokens;
        let is_label = |t: &sims_antics::v2::lexer::Token| matches!(&t.kind, TokenKind::Label(l) if l == label);
        let message = format!("label `'{label}` is never used");
        let Some(kw) = keyword else {
            let at = stmt_span(s);
            // A guard drops at the block's `}`.
            let drops = body.iter().any(|s| matches!(s, V2Stmt::Guard { .. }));
            let declares = body.iter().any(|s| {
                matches!(
                    s,
                    V2Stmt::Let { .. } | V2Stmt::LetSome { .. } | V2Stmt::LetUninit { .. }
                )
            }) || self.binds_const(self.block_braces(at));
            let help = if drops {
                format!(
                    "the block drops its guard at its `}}`; unwrapped (dropping `'{label}: {{` and its `}}`), the guard would drop at the end of the enclosing block instead: keep the block and allow this lint"
                )
            } else {
                self.unwrap_trial(at, label, declares);
                unwrap_unproven_help(label, declares)
            };
            self.warn(UNUSED_LABEL, at, message, Some(help));
            return;
        };
        // A loop keeps its keyword's span: its label is the `'l` `:` before it. A `while let`
        // loop is spanned at its `let` (v3.3 Wave 9B-1, so `while_true` stays quiet): its
        // keyword is the `while` just before.
        let is_ident = |i: usize, w: &str| {
            toks.get(i)
                .is_some_and(|t| matches!(&t.kind, TokenKind::Ident(x) if x == w))
        };
        let kw_index = self.token_at(kw).map(|i| {
            if is_ident(i, "let") && i > 0 && is_ident(i - 1, "while") {
                i - 1
            } else {
                i
            }
        });
        let kw = kw_index.and_then(|i| toks.get(i)).map_or(kw, |t| t.span);
        let label_span = kw_index
            .and_then(|i| Some((toks.get(i.checked_sub(2)?)?, toks.get(i - 1)?)))
            .filter(|(l, colon)| is_label(l) && colon.kind == TokenKind::Colon)
            .map(|(l, _)| l.span);
        let at = label_span.unwrap_or(kw);
        // Lowering keeps a loop label any jump in its body spells, even one naming a
        // same-spelled label of a nested guard / `animate` / `else` scope.
        let (help, fix) = if spells_jump_to(body, label) {
            (
                format!(
                    "a jump inside names a nested label also spelled `'{label}`, and the build keeps this label for it: rename one of them, or keep it and allow this lint"
                ),
                None,
            )
        } else {
            let fix = label_span.and_then(|l_span| {
                let start = self.offset(l_span)?;
                let end = self.offset(kw)?;
                let slice = self.source.get(start..end)?;
                (start < end && slice.starts_with('\'') && !has_comment(slice)).then(|| LintFix {
                    edits: vec![TextEdit {
                        start,
                        end,
                        replacement: String::new(),
                    }],
                    imports: Vec::new(),
                    applicability: Applicability::MachineApplicable,
                })
            });
            (
                format!("remove `'{label}: `; a label no jump names builds nothing"),
                fix,
            )
        };
        self.emit_with_fix(UNUSED_LABEL, at, message, Some(help), None, None, fix);
    }

    /// The index of the token at `at`. Tokens are in source order, so it is searched by
    /// position, and by a scan should that ever not find it.
    pub(super) fn token_at(&self, at: Span) -> Option<usize> {
        let toks = self.tokens;
        let i = toks.partition_point(|t| (t.span.line, t.span.column) < (at.line, at.column));
        if toks.get(i).is_some_and(|t| t.span == at) {
            return Some(i);
        }
        toks.iter().position(|t| t.span == at)
    }

    /// The token indices of the `{` and `}` of the labelled block whose label is at `at`.
    fn block_braces(&self, at: Span) -> Option<(usize, usize)> {
        let toks = self.tokens;
        let open = self
            .token_at(at)
            .map(|i| i + 2)
            .filter(|&i| toks.get(i).is_some_and(|t| t.kind == TokenKind::LBrace))?;
        Some((open, *self.brace_pairs.get(&open)?))
    }

    /// Whether the block between the braces `block` binds a block `const` of its own (a
    /// `const` statement at its top level; the parser has already expanded it). When its
    /// braces are not found, it is taken to (the help then stays cautious).
    pub(super) fn binds_const(&self, block: Option<(usize, usize)>) -> bool {
        let Some((open, close)) = block else {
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

    /// Records the edit unwrapping the labelled block at `at` (dropping `'label: {` and its
    /// `}`), built once the file is ([`unwrap_proofs`]). A body lowering walks more than once
    /// meets the block once per copy: one trial.
    fn unwrap_trial(&mut self, at: Span, label: &str, declares: bool) {
        if self.unbuilt || !self.unwrap_tried.insert((at.line, at.column)) {
            return;
        }
        let Some((open, close)) = self.block_braces(at) else {
            return;
        };
        let toks = self.tokens;
        let (Some(start), Some(open_at), Some(close_at)) = (
            self.offset(at),
            self.offset(toks[open].span),
            self.offset(toks[close].span),
        ) else {
            return;
        };
        if self.source.get(open_at..=open_at) != Some("{")
            || self.source.get(close_at..=close_at) != Some("}")
            || self.source.get(start..open_at + 1).is_none_or(has_comment)
        {
            return;
        }
        self.unwrap_trials.push(UnwrapTrial {
            at,
            label: label.to_owned(),
            declares,
            fixes: vec![
                TextEdit {
                    start,
                    end: open_at + 1,
                    replacement: String::new(),
                },
                TextEdit {
                    start: close_at,
                    end: close_at + 1,
                    replacement: String::new(),
                },
            ],
        });
    }

    /// `let` bindings never read, and `let x: T;` read before any assignment.
    pub(super) fn unused_let(&mut self, list: &[V2Stmt], i: usize) {
        let stmt = &list[i];
        let (span, uninit) = match stmt {
            V2Stmt::Let { span, .. }
            | V2Stmt::LetSome { span, .. }
            | V2Stmt::IfLetSome { span, .. } => (*span, None),
            V2Stmt::LetUninit { span, ty, .. } => (*span, Some(ty)),
            _ => return,
        };
        for name in stmt.binding_names() {
            self.unused_binding(list, i, span, name, uninit);
        }
    }

    fn unused_binding(
        &mut self,
        list: &[V2Stmt],
        i: usize,
        span: Span,
        name: &str,
        uninit: Option<&V2Type>,
    ) {
        // `#[slot(N)] let`: the frame word is pinned so that code addressing it by number
        // (raw `op` bytes, a primitive, another tree sharing the frame) can read or fill
        // it; the source does not say which, and the build keeps every store to it. A
        // `#[param(N)] let` names an argument word, which holds the caller's value and which a
        // primitive (`Snap::to_param(N)`, a `$Param:N` token) may read by number.
        if name.starts_with('_')
            || matches!(
                &list[i],
                V2Stmt::Let { slot: Some(_), .. }
                    | V2Stmt::LetUninit { slot: Some(_), .. }
                    | V2Stmt::LetUninit { param: Some(_), .. }
            )
        {
            return;
        }
        // `if let Some(v)` binds `v` in its `then` block alone.
        let if_let = matches!(&list[i], V2Stmt::IfLetSome { .. });
        let rest = match &list[i] {
            V2Stmt::IfLetSome { then_body, .. } => then_body.as_slice(),
            _ => &list[i + 1..],
        };
        let mut read = false;
        // A raw block that addresses `local[N]` may be reading or writing this binding's
        // slot, which the source does not say.
        let mut by_slot = false;
        // A `#[temp(k)]` binding names `temp[k]` itself, which a later
        // `call_with_temps!(<call>)` passes to its callee unnamed (v3.2 Wave 6G-3): the call
        // reads every temp, so it reads the binding.
        let temp_bound = matches!(
            &list[i],
            V2Stmt::Let { temp: Some(_), .. } | V2Stmt::LetUninit { temp: Some(_), .. }
        );
        walk_stmts(rest, &mut |s| {
            if let V2Stmt::RawAir { code, .. } = s {
                read |= raw_names(code, name);
                by_slot |= raw_indexes(code, "local");
            }
            for (k, e) in stmt_exprs(s).into_iter().enumerate() {
                // The target of a plain `x = ...` is a write, not a read.
                if k == 0
                    && matches!(
                        s,
                        V2Stmt::Assign {
                            op: V2AssignOp::Set,
                            ..
                        }
                    )
                    && is_ident(e, name)
                {
                    continue;
                }
                // `SetToNext::...step(&mut x)` reads `x`; `random(&mut x, ..)` only writes it.
                read |= reads_ident(e, name, &|f| self.local_user_fn(f))
                    || (temp_bound && expr_any(e, &mut is_call_with_temps));
            }
        });
        if by_slot {
            return;
        }
        // `else` bodies of `let Some` cannot see the binding; its own uses are in `rest`.
        if !read && !self.read_by_string_token(name) {
            let note = self.string_token_note(name);
            let help = if matches!(
                &list[i],
                V2Stmt::Let { tuple: Some(_), .. }
                    | V2Stmt::LetSome { tuple: Some(_), .. }
                    | V2Stmt::IfLetSome { tuple: Some(_), .. }
            ) {
                "use `_` to discard this element".to_owned()
            } else if if_let {
                // A name the block already uses (an outer `_v` it reads) would be captured.
                let fresh = std::iter::once(format!("_{name}"))
                    .chain((2..).map(|n| format!("_{name}{n}")))
                    .find(|n| !names_anywhere(rest, n))
                    .unwrap_or_default();
                format!("name it `{fresh}`")
            } else {
                format!("remove it, or name it `_{name}`")
            };
            self.emit(
                UNUSED_DECL,
                span,
                format!("local `{name}` is never read"),
                Some(help),
                None,
                note,
            );
            return;
        }
        if !read {
            return;
        }
        if let Some(ty) = uninit
            && let Some(at) =
                // A `create_object(mode: x)` name skips its read only when the call surely
                // is the builtin: a user `create_object` (an import may bring one, and an
                // object extending a template may declare one) reads it.
                first_unassigned_read(
                    rest,
                    name,
                    &|f| {
                        if f == "create_object" {
                            !self.call_free(f)
                        } else if REL_TRY_HELPERS.contains(&f) {
                            !self.std_rel_sure(f)
                        } else {
                            self.sure_user_fn(f)
                        }
                    },
                    self.raw_edges,
                    &self.enums,
                )
        {
            // The initialized `let` keeps the declared type (`let c: ObjectId = 0;`).
            let init = match ty {
                V2Type::I16 => format!(": `let {name} = 0;`"),
                V2Type::Bool => format!(": `let {name}: bool = false;`"),
                V2Type::ObjectId | V2Type::Guid => {
                    format!(": `let {name}: {} = 0;`", ty.display_name())
                }
                _ => " where it is declared".to_owned(),
            };
            self.emit(
                UNINITIALIZED_LOCAL_READ,
                at,
                format!("`{name}` may be read before it is initialized"),
                Some(format!("assign it on all paths before this read, or initialize it{init}")),
                None,
                Some("SimAntics frames inherit stale `frame_storage` words from earlier popped frames rather than zeroing locals on entry; initialize locals explicitly before reading them".to_owned()),
            );
        }
    }
}
