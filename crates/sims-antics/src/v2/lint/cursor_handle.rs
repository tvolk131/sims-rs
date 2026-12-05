//! `cursor_handle`, the behavioral lift's own rule: each run of statements that reads the
//! object one `stack_obj = E;` put in the cursor, written with a cursor handle
//! (`let obj: Object = E;`, the run's `stack_obj` reads as `obj`). A handle is the cursor
//! under a name (`crate::v2::cursor`), so the rewrite builds the same nodes wherever the run
//! ends before the cursor next moves: the proposal is kept where the object builds the same
//! bytes.

use super::*;
use crate::v2::cursor::{self, CURSOR};

impl FileLinter<'_> {
    /// `cursor_handle` (proposed only in its mode): one proposal per chain of runs of a tree
    /// or hook body (see [`Self::cursor_runs`]), each kept where the object builds the same
    /// bytes.
    pub(super) fn cursor_handles(&mut self, members: &[ObjectMember]) {
        let params = cursor::params_in_source(self.source);
        let mut bodies: Vec<&[V2Stmt]> = Vec::new();
        for m in members {
            match m {
                ObjectMember::Tree(t) => bodies.push(&t.body),
                ObjectMember::ImplObject(i) => {
                    bodies.extend(i.hooks.iter().map(|h| h.body.as_slice()));
                }
                _ => {}
            }
        }
        for body in bodies {
            let Some(name) = self.free_handle_name(body) else {
                continue;
            };
            let mut groups = Vec::new();
            self.cursor_runs(body, &name, params.moving_fns(), &mut groups);
            for (at, edits) in groups {
                let saved = self.stmt.take();
                self.propose(
                    CURSOR_HANDLE,
                    at,
                    "the cursor read as `stack_obj` where a handle names the object".to_owned(),
                    format!(
                        "name the object a `stack_obj = ..;` puts in the cursor: `let {name}: Object = ..;`"
                    ),
                    String::new(),
                    edits,
                    None,
                );
                self.stmt = saved;
            }
        }
    }

    /// A name for the body's handles that no identifier of the file spells (`obj`, or
    /// `obj_N`): every handle of a body may share it, each shadowing the one before.
    fn free_handle_name(&self, body: &[V2Stmt]) -> Option<String> {
        let taken = |name: &str| {
            self.tokens
                .iter()
                .any(|t| matches!(&t.kind, crate::v2::lexer::TokenKind::Ident(n) if n == name))
                || {
                    let mut raw = false;
                    walk_stmts(body, &mut |s| {
                        if let V2Stmt::RawAir { code, .. } = s {
                            raw |= code.contains(name);
                        }
                    });
                    raw
                }
        };
        std::iter::once("obj".to_owned())
            .chain((1..10).map(|n| format!("obj_{n}")))
            .find(|n| !taken(n))
    }

    /// The edits writing each run of `list` (and of the lists nested in it) with a handle:
    /// `stack_obj = E;` becomes `let name: Object = E;` and the `stack_obj` reads of the
    /// statements after it, up to the next that may move the cursor, read `name`, as do those
    /// of that statement's value when it is itself `stack_obj = <value>;` (read before it
    /// moves). The runs such a statement chains (its own run starts there) are one group;
    /// each group, with the span of its first run, is one proposal.
    fn cursor_runs(
        &self,
        list: &[V2Stmt],
        name: &str,
        moving_fns: &BTreeSet<String>,
        groups: &mut Vec<(Span, Vec<TextEdit>)>,
    ) {
        // The open group and the index of the statement its last run ends at.
        let mut open: Option<(Span, Vec<TextEdit>, usize)> = None;
        for (i, s) in list.iter().enumerate() {
            for b in cursor::stmt_lists(s) {
                self.cursor_runs(b, name, moving_fns, groups);
            }
            let V2Stmt::Assign {
                span,
                target,
                op: V2AssignOp::Set,
                pad4: None,
                ..
            } = s
            else {
                continue;
            };
            if !matches!(target, V2Expr::Ident(_, n) if n == CURSOR) {
                continue;
            }
            let Some(at) = self.offset(*span) else {
                continue;
            };
            if !self.source[at..].starts_with(CURSOR) {
                continue;
            }
            // The statement just above, a `=>`, makes this an arm's bare statement.
            if self
                .token_at(*span)
                .and_then(|t| t.checked_sub(1))
                .is_some_and(|t| self.tokens[t].kind == crate::v2::lexer::TokenKind::FatArrow)
            {
                continue;
            }
            let end = list[i + 1..]
                .iter()
                .position(|s| cursor::moves_cursor(s, moving_fns))
                .map_or(list.len(), |k| i + 1 + k);
            let mut reads: Vec<Span> = Vec::new();
            walk_stmts(&list[i + 1..end], &mut |s| {
                for e in stmt_exprs(s) {
                    cursor_reads(e, &mut reads);
                }
            });
            if let Some(V2Stmt::Assign {
                target,
                op: V2AssignOp::Set,
                value,
                ..
            }) = list.get(end)
                && matches!(target, V2Expr::Ident(_, n) if n == CURSOR)
                && !cursor::moves_cursor_expr(value, moving_fns)
            {
                cursor_reads(value, &mut reads);
            }
            reads.sort_by_key(|r| (r.line, r.column));
            reads.dedup();
            let mut run = Vec::with_capacity(reads.len() + 1);
            for r in reads {
                match self.offset(r) {
                    Some(from) if self.source[from..].starts_with(CURSOR) => run.push(TextEdit {
                        start: from,
                        end: from + CURSOR.len(),
                        replacement: name.to_owned(),
                    }),
                    _ => {
                        run.clear();
                        break;
                    }
                }
            }
            // A run chained to the open group's last joins it, even when it reads nothing.
            let joins = open.as_ref().is_some_and(|(_, _, until)| *until == i);
            if !joins && let Some((at, edits, _)) = open.take() {
                groups.push((at, edits));
            }
            if run.is_empty() {
                if let Some(group) = &mut open {
                    group.2 = end;
                }
                continue;
            }
            run.insert(
                0,
                TextEdit {
                    start: at,
                    end: at + CURSOR.len(),
                    replacement: format!("let {name}: Object"),
                },
            );
            match &mut open {
                Some((_, edits, until)) => {
                    edits.extend(run);
                    *until = end;
                }
                None => open = Some((*span, run, end)),
            }
        }
        if let Some((at, edits, _)) = open {
            if !edits.is_empty() {
                groups.push((at, edits));
            }
        }
    }
}

/// The spans of each `stack_obj` that `e` reads (a closure's body included).
fn cursor_reads(e: &V2Expr, out: &mut Vec<Span>) {
    walk_expr(e, &mut |x| match x {
        V2Expr::Ident(span, n) if n == CURSOR => out.push(*span),
        V2Expr::Closure { body, .. } | V2Expr::Block { body, .. } => {
            walk_stmts(body, &mut |s| {
                for e in stmt_exprs(s) {
                    cursor_reads(e, out);
                }
            });
        }
        _ => {}
    });
}
