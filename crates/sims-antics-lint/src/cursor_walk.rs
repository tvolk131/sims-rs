//! `cursor_walk`, a lift rule: the step loop that walks the cursor over the objects a
//! `SetToNext` step finds, `stack_obj = 0; while SetToNext::X(..).step() { .. }`, written as
//! the walk `for obj in SetToNext::X(..) { .. }` (`#[stack_obj] for` for a step that names its
//! destination, `.step(&mut stack_obj)`), its body's reads of the cursor named by the binding.
//! The walk is that loop (`sims_antics::v2::cursor` rewrites it back before lowering), so each
//! rewrite builds the same nodes; the proposal is kept where the object builds the same bytes.
//!
//! A loop whose body moves the cursor (which the walk does not allow), a loop whose head spans
//! lines, and a loop holding a comment where an edit goes are left alone.

use super::*;
use sims_antics::v2::cursor::{self, CURSOR};
use sims_antics::v2::lexer::TokenKind as K;

/// `let name: Object = stack_obj;`: a handle of the cursor as it is.
fn cursor_handle_name(s: &V2Stmt) -> Option<&str> {
    match s {
        V2Stmt::Let {
            name,
            tuple: None,
            ty: Some(V2Type::Object),
            init: V2Expr::Ident(_, c),
            slot: None,
            ..
        } if c == CURSOR => Some(name),
        _ => None,
    }
}

/// The `SetToNext` chain a walk's step steps, and whether the step names `stack_obj` as its
/// destination: `CHAIN.step()` / `CHAIN.step(&mut stack_obj)`.
fn walk_step(cond: &V2Expr) -> Option<bool> {
    let V2Expr::MethodCall {
        receiver,
        method,
        args,
        type_args,
        ..
    } = cond
    else {
        return None;
    };
    if method != "step" || !type_args.is_empty() {
        return None;
    }
    let dest = match args.as_slice() {
        [] => false,
        [a] if matches!(&a.value, V2Expr::MutRef { inner, .. }
            if matches!(inner.as_ref(), V2Expr::Ident(_, n) if n == CURSOR)) =>
        {
            true
        }
        _ => return None,
    };
    // The chain down to `SetToNext::mode(..)`, none of its steps a `.step` or `.take`.
    let mut cur = receiver.as_ref();
    loop {
        match cur {
            V2Expr::MethodCall {
                receiver, method, ..
            } if method != "step" && method != "take" => cur = receiver,
            V2Expr::Call { callee, .. }
                if matches!(callee.as_ref(), V2Expr::Path(_, segs)
                    if segs.len() == 2 && segs[0] == "SetToNext") =>
            {
                return Some(dest);
            }
            _ => return None,
        }
    }
}

/// The statement lists of the file's trees, hooks, handlers, guards and functions.
pub(super) fn member_bodies(members: &[ObjectMember]) -> Vec<&[V2Stmt]> {
    let mut bodies: Vec<&[V2Stmt]> = Vec::new();
    for m in members {
        match m {
            ObjectMember::Tree(t) => bodies.push(&t.body),
            ObjectMember::ImplObject(i) => {
                bodies.extend(i.hooks.iter().map(|h| h.body.as_slice()));
            }
            ObjectMember::Interaction(i) => {
                bodies.push(&i.run_body);
                if let Some(g) = &i.guard
                    && let sims_antics::v2::ast::GuardBody::Block(b) = &g.kind
                {
                    bodies.push(b);
                }
            }
            ObjectMember::Functional(f) => {
                bodies.push(&f.body);
                if let Some(g) = &f.guard
                    && let sims_antics::v2::ast::GuardBody::Block(b) = &g.kind
                {
                    bodies.push(b);
                }
            }
            ObjectMember::Fn(f) => bodies.push(&f.body),
            _ => {}
        }
    }
    bodies
}

impl FileLinter<'_> {
    /// `cursor_walk` (proposed only in its mode): each `SetToNext` step loop of the file's
    /// trees, hooks and handlers, written as the walk, kept where the object builds the same
    /// bytes.
    pub(super) fn cursor_walks(&mut self, members: &[ObjectMember]) {
        let Some(params) = cursor::params_in_unresolved_source(self.source) else {
            return;
        };
        let name = self
            .file_handle_name(members)
            .unwrap_or_else(|| "obj".to_owned());
        let mut proposals: Vec<(Span, Vec<TextEdit>, String)> = Vec::new();
        for body in member_bodies(members) {
            self.walks_in(body, &name, params.moving_fns(), &mut proposals);
        }
        for (at, edits, head) in proposals {
            let saved = self.stmt.take();
            self.propose(
                CURSOR_WALK,
                at,
                "a `SetToNext` step loop walking the cursor, written with `stack_obj`".to_owned(),
                format!("walk the objects with `{head}`; it builds the same nodes"),
                head,
                edits,
                None,
            );
            self.stmt = saved;
        }
    }

    /// The walks of `list` and of every list nested in it.
    fn walks_in(
        &self,
        list: &[V2Stmt],
        name: &str,
        moving_fns: &cursor::MovingFns,
        out: &mut Vec<(Span, Vec<TextEdit>, String)>,
    ) {
        for (i, s) in list.iter().enumerate() {
            for b in cursor::stmt_lists(s) {
                self.walks_in(b, name, moving_fns, out);
            }
            if let Some(found) = self.cursor_walk(list, i, name, moving_fns) {
                out.push(found);
            }
        }
    }

    /// `stack_obj = 0;` at `list[i]` and the step loop right after it, as the walk's edits.
    fn cursor_walk(
        &self,
        list: &[V2Stmt],
        i: usize,
        name: &str,
        moving_fns: &cursor::MovingFns,
    ) -> Option<(Span, Vec<TextEdit>, String)> {
        let V2Stmt::Assign {
            span: zspan,
            target,
            op: V2AssignOp::Set,
            value: V2Expr::Int(_, 0),
            pad4: None,
        } = &list[i]
        else {
            return None;
        };
        if !matches!(target, V2Expr::Ident(_, n) if n == CURSOR) {
            return None;
        }
        let Some(V2Stmt::While {
            span,
            cond,
            cancel_on_abort: false,
            body,
            label,
        }) = list.get(i + 1)
        else {
            return None;
        };
        let dest = walk_step(cond)?;
        if body.iter().any(|s| cursor::moves_cursor(s, moving_fns)) {
            return None;
        }
        // `stack_obj = 0;` alone, starting its line, then `['l:] while`.
        let line_start = self.stmt_line_start(&list[i])?;
        let z = self.token_at(*zspan)?;
        let kinds: Vec<&K> = (z..z + 4)
            .filter_map(|k| self.tokens.get(k).map(|t| &t.kind))
            .collect();
        if !matches!(
            kinds.as_slice(),
            [K::Ident(c), K::Assign, K::Int(0), K::Semicolon] if c == CURSOR
        ) {
            return None;
        }
        // The `while` (a labelled loop's span is its `while` too).
        let while_at = self.token_at(*span)?;
        if !matches!(&self.tokens[while_at].kind, K::Ident(w) if w == "while") {
            return None;
        }
        let label_text = match label {
            Some(_) => {
                if while_at != z + 6 || !matches!(self.tokens[z + 4].kind, K::Label(_)) {
                    return None;
                }
                let from = self.offset(self.tokens[z + 4].span)?;
                let to = self.offset(self.tokens[while_at].span)?;
                format!("{} ", self.source.get(from..to)?.trim())
            }
            None if while_at == z + 4 => String::new(),
            None => return None,
        };
        let (head, open, close) = self.head_test(while_at)?;
        let walk = head
            .strip_suffix(".step()")
            .or_else(|| head.strip_suffix(".step(&mut stack_obj)"))?;
        if !walk.starts_with("SetToNext::") || walk.contains('\n') {
            return None;
        }
        let z_off = self.offset(self.tokens[z].span)?;
        let open_off = self.offset(self.tokens[open].span)?;
        let indent = self.source.get(line_start..z_off)?;
        if !indent.trim().is_empty() {
            return None;
        }
        // The body's handle of the cursor, if it starts with one.
        let handle = body.first().and_then(cursor_handle_name);
        let handle_toks = match (handle, body.first()) {
            (Some(_), Some(first)) => {
                let h = self.token_at(stmt_span(first))?;
                let semi = (h..close).find(|&k| self.tokens[k].kind == K::Semicolon)?;
                Some((h, semi))
            }
            _ => None,
        };
        // The body's reads of the cursor (not a field `.stack_obj`, a path segment
        // `X::stack_obj`, a struct field `stack_obj: v`, or `#[stack_obj]`).
        let reads: Vec<usize> = (open + 1..close)
            .filter(|&k| {
                matches!(&self.tokens[k].kind, K::Ident(w) if w == CURSOR)
                    && !matches!(
                        self.tokens[k - 1].kind,
                        K::Dot | K::HashBracket | K::ColonColon
                    )
                    && !matches!(
                        self.tokens.get(k + 1).map(|t| &t.kind),
                        Some(K::ColonColon | K::Colon)
                    )
                    && handle_toks.is_none_or(|(h, semi)| !(h..=semi).contains(&k))
            })
            .collect();
        let binding = match handle {
            Some(h) => h.to_owned(),
            None if reads.is_empty() => "_".to_owned(),
            None => {
                let used = |n: &str| {
                    (open + 1..close).any(|k| matches!(&self.tokens[k].kind, K::Ident(w) if w == n))
                };
                std::iter::once(name.to_owned())
                    .chain((2..10).map(|n| format!("{name}_{n}")))
                    .find(|n| !used(n))?
            }
        };
        let attr = if dest {
            "#[stack_obj] ".to_owned()
        } else {
            String::new()
        };
        let head = format!("{attr}{label_text}for {binding} in {walk}");
        let mut edits = vec![TextEdit {
            start: z_off,
            end: open_off,
            replacement: format!("{head} "),
        }];
        if let Some((h, semi)) = handle_toks {
            // The handle's line goes: it alone is on it.
            let from = self.offset(self.tokens[h].span)?;
            let h_line = self.source[..from].rfind('\n').map_or(0, |n| n + 1);
            let end = self.offset(self.tokens[semi].span)? + 1;
            let line_end = self.source[end..].find('\n').map(|n| end + n + 1)?;
            if !self.source[h_line..from].trim().is_empty()
                || !self.source[end..line_end].trim().is_empty()
            {
                return None;
            }
            edits.push(TextEdit {
                start: h_line,
                end: line_end,
                replacement: String::new(),
            });
        }
        for k in reads {
            let from = self.offset(self.tokens[k].span)?;
            edits.push(TextEdit {
                start: from,
                end: from + CURSOR.len(),
                replacement: binding.clone(),
            });
        }
        Some((*zspan, edits, head))
    }
}
