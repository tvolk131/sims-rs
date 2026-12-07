//! `cursor_target`, a lift rule: a move of the cursor, `stack_obj = o;`, right before a
//! statement whose primitive acts on the cursor's object (`PushInteraction`, `Rel::from_me()`
//! / `Rel::to_me()`, `GoToRelative`, `Route`, `look_towards(0|2|3)`, `notify_out_of_idle()`;
//! the `prim_schema` rows whose target is the cursor), written as the primitive's `.on(o)`.
//! The statement with `.on(o)` is that move and the statement without it
//! (`sims_antics::v2::cursor` rewrites it back before lowering), so each rewrite builds the
//! same nodes; the proposal is kept where the object builds the same bytes.
//!
//! A move that does not stand alone on its line, an `o` that spans lines or holds a comment,
//! an `o` or a chain that reads or moves the cursor, and a chain naming a cursor handle (whose
//! read would come after the move) are left alone.

use super::cursor_walk::member_bodies;
use super::*;
use sims_antics::v2::cursor::{self, CURSOR};
use sims_antics::v2::lexer::TokenKind as K;

impl FileLinter<'_> {
    /// `cursor_target` (proposed only in its mode): each move of the cursor right before a
    /// primitive acting on its object in the file's trees, hooks and handlers, written as the
    /// primitive's `.on(o)`, kept where the object builds the same bytes.
    pub(super) fn cursor_targets(&mut self, members: &[ObjectMember]) {
        let Some(params) = cursor::params_in_unresolved_source(self.source) else {
            return;
        };
        let bodies = member_bodies(members);
        let handles = cursor::handle_names(members, &bodies);
        let mut proposals: Vec<(Span, Vec<TextEdit>, String)> = Vec::new();
        for body in bodies {
            self.targets_in(body, params.moving_fns(), &handles, &mut proposals);
        }
        for (at, edits, on) in proposals {
            let saved = self.stmt.take();
            self.propose(
                CURSOR_TARGET,
                at,
                "a move of the cursor right before a primitive acting on its object, written with `stack_obj`".to_owned(),
                format!("name the object with `{on}`; it builds the same nodes"),
                on,
                edits,
                None,
            );
            self.stmt = saved;
        }
    }

    /// The targets of `list` and of every list nested in it.
    fn targets_in(
        &self,
        list: &[V2Stmt],
        moving_fns: &cursor::MovingFns,
        handles: &BTreeSet<String>,
        out: &mut Vec<(Span, Vec<TextEdit>, String)>,
    ) {
        for (i, s) in list.iter().enumerate() {
            for b in cursor::stmt_lists(s) {
                self.targets_in(b, moving_fns, handles, out);
            }
            if let Some(found) = self.cursor_target(list, i, moving_fns, handles) {
                out.push(found);
            }
        }
    }

    /// `stack_obj = o;` at `list[i]` and the statement right after it whose primitive acts on
    /// the cursor's object, as the edits writing it with `.on(o)`.
    fn cursor_target(
        &self,
        list: &[V2Stmt],
        i: usize,
        moving_fns: &cursor::MovingFns,
        handles: &BTreeSet<String>,
    ) -> Option<(Span, Vec<TextEdit>, String)> {
        let V2Stmt::Assign {
            span,
            target,
            op: V2AssignOp::Set,
            value,
            pad4: None,
        } = &list[i]
        else {
            return None;
        };
        if !matches!(target, V2Expr::Ident(_, n) if n == CURSOR) {
            return None;
        }
        let root = cursor::target_fold(value, list.get(i + 1)?, moving_fns, handles)?;
        // `stack_obj = o;` alone on its line, `o` on it with no comment.
        let z = self.token_at(*span)?;
        if !matches!(&self.tokens.get(z)?.kind, K::Ident(c) if c == CURSOR)
            || self.tokens.get(z + 1)?.kind != K::Assign
        {
            return None;
        }
        let semi = (z + 2..self.tokens.len()).find(|&k| self.tokens[k].kind == K::Semicolon)?;
        let z_off = self.offset(self.tokens[z].span)?;
        let line_start = self.source[..z_off].rfind('\n').map_or(0, |n| n + 1);
        if !self.source[line_start..z_off].trim().is_empty() {
            return None;
        }
        let from = self.offset(self.tokens[z + 2].span)?;
        let semi_off = self.offset(self.tokens[semi].span)?;
        let o = self.source.get(from..semi_off)?.trim();
        if o.is_empty() || o.contains('\n') || o.contains("//") || o.contains("/*") {
            return None;
        }
        let line_end = self.source[semi_off..]
            .find('\n')
            .map(|n| semi_off + n + 1)?;
        if !self.source[semi_off + 1..line_end].trim().is_empty() {
            return None;
        }
        // The `)` closing the root call's arguments.
        let c = self.token_at(root.span())?;
        let open = (c..self.tokens.len()).find(|&k| self.tokens[k].kind == K::LParen)?;
        let mut depth = 0usize;
        let mut close = None;
        for k in open..self.tokens.len() {
            match self.tokens[k].kind {
                K::LParen => depth += 1,
                K::RParen => {
                    depth -= 1;
                    if depth == 0 {
                        close = Some(k);
                        break;
                    }
                }
                K::Eof => return None,
                _ => {}
            }
        }
        let close_off = self.offset(self.tokens[close?].span)? + 1;
        let on = format!(".on({o})");
        let edits = vec![
            TextEdit {
                start: line_start,
                end: line_end,
                replacement: String::new(),
            },
            TextEdit {
                start: close_off,
                end: close_off,
                replacement: on.clone(),
            },
        ];
        Some((*span, edits, on))
    }
}
