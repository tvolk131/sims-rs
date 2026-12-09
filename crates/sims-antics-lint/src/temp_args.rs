//! `temp_args`, a lift rule: the run `temp[0] = v0; .. temp[n-1] = vn-1;` right before a call
//! taking its arguments in the temps (the pass-through `f(temps)`, or an argless call of a
//! tree, `self.f()`, or of a library fn, `m::f()`), written as the call's last argument
//! `temps(v0, .., vn-1)`. The call with `temps(..)` is that run and the call
//! (`sims_antics::v2::temp_args` rewrites it back before lowering), so each rewrite builds the
//! same nodes; the proposal is kept where the object builds the same bytes.
//!
//! A run whose statements do not each stand alone on consecutive lines right before the call,
//! a value that spans lines, holds a comment, reads a temp or names another raw register (it
//! stays quarantined), or may move the cursor, a value after the first that calls anything but
//! `random(..)` (the form refuses it), and a call whose site the form does not take are left
//! alone.
//!
//! `temps(..)` is the lifter's intermediate form, which parses under its guard alone (v3.2
//! Wave 6G-3, `sims_antics::v2::temp_args`): the lift's last pass writes each call as the
//! typed call or `call_with_temps!`. So the rule is proposed in the lift's mode under that
//! guard alone, and never offers a user's file `temps(..)`.

use super::cursor_walk::member_bodies;
use super::*;
use sims_antics::v2::cursor;
use sims_antics::v2::lexer::TokenKind as K;
use sims_antics::v2::temp_args::{
    MAX_STAGED, TEMPS, call_other_than_draw, is_staged_temps, reads_temp, staged_call,
};

/// The words a value naming one of them would keep quarantined.
const RAW_WORDS: [&str; 7] = [
    "temp[",
    "local[",
    "param[",
    "stack_obj",
    ".person[",
    ".data[",
    "unsafe",
];

/// `temp[k] = v;`: `k` and `v`.
fn temp_store(s: &V2Stmt) -> Option<(i64, &V2Expr)> {
    let V2Stmt::Assign {
        target: V2Expr::Index { base, index: k, .. },
        op: V2AssignOp::Set,
        value,
        pad4: None,
        ..
    } = s
    else {
        return None;
    };
    match (base.as_ref(), k.as_ref()) {
        (V2Expr::Ident(_, t), V2Expr::Int(_, k)) if t == "temp" => Some((*k, value)),
        _ => None,
    }
}

/// How the call takes the staged words: in place of its last argument, the bare `temps`
/// (`Some(span)`), or between its empty parentheses (`None`).
type Slot = Option<Span>;

impl FileLinter<'_> {
    /// `temp_args` (proposed only in its mode): each run of temp stores right before a call
    /// taking its arguments in the temps in the file's trees, hooks and handlers, written as
    /// the call's `temps(..)`, kept where the object builds the same bytes.
    pub(super) fn temp_args(&mut self, members: &[ObjectMember]) {
        if !sims_antics::v2::temp_args::pass_through_allowed() {
            return;
        }
        let moving =
            cursor::params_in_unresolved_source(self.source).map(|p| p.moving_fns().clone());
        let bodies = member_bodies(members);
        let mut proposals: Vec<(Span, Vec<TextEdit>, String)> = Vec::new();
        for body in bodies {
            self.staged_in(body, moving.as_ref(), &mut proposals);
        }
        for (at, edits, staged) in proposals {
            let saved = self.stmt.take();
            self.propose(
                TEMP_ARGS,
                at,
                "a call's arguments staged in the temps by raw stores right before it".to_owned(),
                format!("pass them with `{staged}`; it builds the same nodes"),
                staged,
                edits,
                None,
            );
            self.stmt = saved;
        }
    }

    /// The runs of `list` and of every list nested in it.
    fn staged_in(
        &self,
        list: &[V2Stmt],
        moving: Option<&cursor::MovingFns>,
        out: &mut Vec<(Span, Vec<TextEdit>, String)>,
    ) {
        for (i, s) in list.iter().enumerate() {
            for b in cursor::stmt_lists(s) {
                self.staged_in(b, moving, out);
            }
            if let Some(found) = self.staged_args(list, i, moving) {
                out.push(found);
            }
        }
    }

    /// The call of `list[i]` and the run of temp stores right before it, as the edits writing
    /// the run as the call's `temps(..)`.
    fn staged_args(
        &self,
        list: &[V2Stmt],
        i: usize,
        moving: Option<&cursor::MovingFns>,
    ) -> Option<(Span, Vec<TextEdit>, String)> {
        let call = staged_call(&list[i])?;
        let slot = call_slot(call)?;
        // The run: `temp[0]` .. `temp[n-1]`, in order, ending right before the call.
        let (top, _) = temp_store(list.get(i.checked_sub(1)?)?)?;
        let n = usize::try_from(top).ok()? + 1;
        if n > MAX_STAGED || n > i {
            return None;
        }
        let first = i - n;
        let mut values: Vec<String> = Vec::with_capacity(n);
        let mut lines: Vec<(usize, usize)> = Vec::with_capacity(n);
        for (k, s) in list[first..i].iter().enumerate() {
            let (t, value) = temp_store(s)?;
            if usize::try_from(t).ok()? != k
                || reads_temp(value)
                || expr_any(value, &mut is_staged_temps)
                || (k > 0 && call_other_than_draw(value).is_some())
                || moving.is_none_or(|m| cursor::moves_cursor_expr(value, m))
            {
                return None;
            }
            let (line, text) = self.store_line(s)?;
            if RAW_WORDS.iter().any(|w| text.contains(w)) {
                return None;
            }
            lines.push(line);
            values.push(text);
        }
        // Consecutive lines, the call's statement starting on the next.
        if lines.windows(2).any(|w| w[0].1 != w[1].0) {
            return None;
        }
        let stmt_at = self.offset(stmt_span(&list[i]))?;
        let run_end = lines.last()?.1;
        let gap = self.source.get(run_end..stmt_at)?;
        if gap.contains('\n') || !gap.trim().is_empty() {
            return None;
        }
        let staged = format!("{TEMPS}({})", values.join(", "));
        let call_edit = match slot {
            Some(arg) => {
                let z = self.token_at(arg)?;
                if !matches!(&self.tokens[z].kind, K::Ident(w) if w == TEMPS) {
                    return None;
                }
                let at = self.offset(arg)?;
                TextEdit {
                    start: at,
                    end: at + TEMPS.len(),
                    replacement: staged.clone(),
                }
            }
            None => {
                let c = self.token_at(call.span())?;
                let open = (c..self.tokens.len()).find(|&k| self.tokens[k].kind == K::LParen)?;
                if self.tokens.get(open + 1)?.kind != K::RParen {
                    return None;
                }
                let at = self.offset(self.tokens[open + 1].span)?;
                TextEdit {
                    start: at,
                    end: at,
                    replacement: staged.clone(),
                }
            }
        };
        let edits = vec![
            TextEdit {
                start: lines[0].0,
                end: run_end,
                replacement: String::new(),
            },
            call_edit,
        ];
        Some((stmt_span(&list[first]), edits, staged))
    }

    /// The line of the store `temp[k] = v;` (from its start to past its newline), which holds
    /// it alone, and the text of `v`, on that line with no comment.
    fn store_line(&self, s: &V2Stmt) -> Option<((usize, usize), String)> {
        let z = self.token_at(stmt_span(s))?;
        let t = &self.tokens;
        if !matches!(&t.get(z)?.kind, K::Ident(w) if w == "temp")
            || t.get(z + 1)?.kind != K::LBracket
            || !matches!(t.get(z + 2)?.kind, K::Int(_))
            || t.get(z + 3)?.kind != K::RBracket
            || t.get(z + 4)?.kind != K::Assign
        {
            return None;
        }
        let semi = (z + 5..t.len()).find(|&k| t[k].kind == K::Semicolon)?;
        let z_off = self.offset(t[z].span)?;
        let line_start = self.source[..z_off].rfind('\n').map_or(0, |n| n + 1);
        if !self.source[line_start..z_off].trim().is_empty() {
            return None;
        }
        let from = self.offset(t[z + 5].span)?;
        if self.source.get(z_off..from)?.contains('\n') {
            return None;
        }
        let semi_off = self.offset(t[semi].span)?;
        let v = self.source.get(from..semi_off)?.trim();
        if v.is_empty() || v.contains('\n') || v.contains("//") || v.contains("/*") {
            return None;
        }
        let line_end = self.source[semi_off..]
            .find('\n')
            .map(|n| semi_off + n + 1)?;
        if !self.source[semi_off + 1..line_end].trim().is_empty() {
            return None;
        }
        Some(((line_start, line_end), v.to_owned()))
    }
}

/// How `call` takes staged words ([`Slot`]): its last argument is the bare `temps`, or it is an
/// argless call of a tree (`self.f()`) or of a library fn (`m::f()`).
fn call_slot(call: &V2Expr) -> Option<Slot> {
    let args = match call {
        V2Expr::Call { args, .. } | V2Expr::MethodCall { args, .. } => args,
        _ => return None,
    };
    if let Some(last) = args.last() {
        return matches!(&last.value, V2Expr::Ident(_, w) if w == TEMPS)
            .then_some(Some(last.value.span()));
    }
    let tree_or_library = match call {
        V2Expr::MethodCall {
            receiver,
            type_args,
            ..
        } => {
            type_args.is_empty() && matches!(receiver.as_ref(), V2Expr::Ident(_, r) if r == "self")
        }
        V2Expr::Call {
            callee, type_args, ..
        } => type_args.is_empty() && matches!(callee.as_ref(), V2Expr::Path(_, p) if p.len() == 2),
        _ => false,
    };
    tree_or_library.then_some(None)
}
