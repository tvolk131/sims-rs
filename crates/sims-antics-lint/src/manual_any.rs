//! `manual_any`: a search loop over objects that returns as soon as one passes,
//! `for p in lot.sims() { if test { return true; } } false`, instead of
//! `lot.sims().any(|p| test)` (also from the `SetToNext` cursor loop it lowers to).

use super::*;
use sims_antics::v2::lexer::TokenKind as K;

/// The value `s` returns, when it is `return true;` / `return false;` (or a tail of either).
fn returned_bool(s: &V2Stmt) -> Option<bool> {
    match s {
        V2Stmt::Return {
            value: Some(V2Expr::Bool(_, b)),
            bare_error: false,
            ..
        } => Some(*b),
        _ => None,
    }
}

/// A search loop [`FileLinter::search_loop`] reads.
struct SearchLoop {
    /// The loop's head: `p in ITER`, or the `while` test.
    head: String,
    /// The `if` test's source range.
    test: std::ops::Range<usize>,
    /// The `if` and its `{`.
    if_tokens: (usize, usize),
    /// The return after the loop is a tail (no `return`).
    tail: bool,
    /// Where the return after the loop ends.
    end: usize,
}

impl FileLinter<'_> {
    /// `manual_any`: `for p in ITER { if test { return b; } }` over an object iterator
    /// (`lot.sims()`, `lot.objects()`, `self.parts()`, `objects_by_guid(..)`,
    /// `objects_of::<T>()`, each with a `.take(n)`), followed by `return !b;` (or a tail
    /// `!b`), written as the tree's result `return ITER.any(|p| test);` (`!ITER.any(..)` when
    /// `b` is `false`; a tail stays a tail). Reported only where the rewrite builds the same
    /// bytes (the rewrite is the fix): `.any` in a tree's result lowers to that loop.
    ///
    /// A loop with a label, an `else`, a `_` binding or a body of anything else, a test or
    /// iterator written over several lines, and a loop holding a comment are left alone.
    pub(super) fn manual_any(&mut self, list: &[V2Stmt], i: usize) {
        let V2Stmt::ForEach {
            span,
            binding,
            iter,
            cancel_on_abort: false,
            body,
            else_body: None,
            label: None,
        } = &list[i]
        else {
            return;
        };
        if binding == "_"
            || !matches!(
                iter.base(),
                ForEachIter::LotSims
                    | ForEachIter::LotObjects
                    | ForEachIter::SelfParts
                    | ForEachIter::ObjectsByGuid(_)
                    | ForEachIter::ObjectsOf { .. }
            )
        {
            return;
        }
        let [
            V2Stmt::If {
                then_body,
                else_body,
                ..
            },
        ] = body.as_slice()
        else {
            return;
        };
        let ([ret], []) = (then_body.as_slice(), else_body.as_slice()) else {
            return;
        };
        let (Some(hit), Some(after)) =
            (returned_bool(ret), list.get(i + 1).and_then(returned_bool))
        else {
            return;
        };
        if hit == after || self.stmt_line_start(&list[i]).is_none() {
            return;
        }
        // `for p in ITER {`: the iterator's text.
        let Some(at) = self.token_at(*span) else {
            return;
        };
        if !matches!(&self.tokens[at].kind, K::Ident(w) if w == "for") {
            return;
        }
        let Some(found) = self.search_loop(at, &list[i + 1]) else {
            return;
        };
        let Some(iter_text) = found
            .head
            .strip_prefix(binding.as_str())
            .and_then(|r| r.trim_start().strip_prefix("in "))
            .map(str::trim)
        else {
            return;
        };
        let Some(test) = self.source.get(found.test.clone()).map(str::trim) else {
            return;
        };
        if iter_text.contains('\n') {
            return;
        }
        let Some(from) = self.offset(self.tokens[at].span) else {
            return;
        };
        let search = format!(
            "{}{iter_text}.any(|{binding}| {test})",
            if hit { "" } else { "!" }
        );
        self.propose_any(*span, from, &found, (hit, after), search);
    }

    /// `manual_any` on the cursor loop the `for` above lowers to: `stack_obj = 0;` and
    /// `while SetToNext::person().step(&mut stack_obj) { if test { return b; } }` (or
    /// `::all()`, `::guid(g)`), followed by `return !b;` (or a tail `!b`), written
    /// `lot.sims().any(|p| test)` (`lot.objects()`, `objects_by_guid(g)`) with the test's
    /// `stack_obj` named by the binding. Reported only where the rewrite builds the same
    /// bytes; a test that never names `stack_obj` is left alone.
    pub(super) fn manual_any_cursor(&mut self, list: &[V2Stmt], i: usize) {
        let (
            Some(V2Stmt::While {
                span,
                body,
                label: None,
                cancel_on_abort: false,
                ..
            }),
            Some(ret),
        ) = (list.get(i + 1), list.get(i + 2))
        else {
            return;
        };
        let [
            V2Stmt::If {
                then_body,
                else_body,
                ..
            },
        ] = body.as_slice()
        else {
            return;
        };
        let ([inner], []) = (then_body.as_slice(), else_body.as_slice()) else {
            return;
        };
        let (Some(hit), Some(after)) = (returned_bool(inner), returned_bool(ret)) else {
            return;
        };
        if hit == after || self.stmt_line_start(&list[i]).is_none() {
            return;
        }
        // `stack_obj = 0;`, alone.
        let Some(z) = self.token_at(stmt_span(&list[i])) else {
            return;
        };
        let kinds: Vec<&K> = (z..z + 4)
            .filter_map(|k| self.tokens.get(k).map(|t| &t.kind))
            .collect();
        if !matches!(
            kinds.as_slice(),
            [K::Ident(c), K::Assign, K::Int(0), K::Semicolon] if c == "stack_obj"
        ) {
            return;
        }
        let Some(at) = self.token_at(*span) else {
            return;
        };
        if at != z + 4 || !matches!(&self.tokens[at].kind, K::Ident(w) if w == "while") {
            return;
        }
        let Some(found) = self.search_loop(at, ret) else {
            return;
        };
        let Some(walk) = found
            .head
            .strip_prefix("SetToNext::")
            .and_then(|h| h.strip_suffix(".step(&mut stack_obj)"))
        else {
            return;
        };
        let iter_text = match walk {
            "person()" => "lot.sims()".to_owned(),
            "all()" => "lot.objects()".to_owned(),
            _ => match walk
                .strip_prefix("guid(")
                .and_then(|g| g.strip_suffix(')'))
                .filter(|g| !g.contains(['(', ')', '\n']))
            {
                Some(g) => format!("objects_by_guid({})", g.trim()),
                None => return,
            },
        };
        // The test, its `stack_obj` (not a field) named by a binding it does not use.
        let (if_at, if_open) = found.if_tokens;
        let names = |w: &str| {
            (if_at..if_open).any(|k| matches!(&self.tokens[k].kind, K::Ident(x) if x == w))
        };
        let Some(binding) = ["p", "o", "x", "obj"].into_iter().find(|b| !names(b)) else {
            return;
        };
        let mut test = String::new();
        let mut last = found.test.start;
        let mut named = false;
        for k in if_at + 1..if_open {
            if matches!(&self.tokens[k].kind, K::Ident(x) if x == "stack_obj")
                && self.tokens[k - 1].kind != K::Dot
            {
                let Some(w) = self.offset(self.tokens[k].span) else {
                    return;
                };
                test.push_str(&self.source[last..w]);
                test.push_str(binding);
                last = w + "stack_obj".len();
                named = true;
            }
        }
        test.push_str(&self.source[last..found.test.end]);
        if !named {
            return;
        }
        let Some(from) = self.offset(self.tokens[z].span) else {
            return;
        };
        let search = format!(
            "{}{iter_text}.any(|{binding}| {})",
            if hit { "" } else { "!" },
            test.trim()
        );
        self.propose_any(*span, from, &found, (hit, after), search);
    }

    /// The loop at token `at` (`for ..` or `while ..`) whose body is one `if test { .. }`,
    /// and the return `ret` after it, as [`SearchLoop`]: `None` where either spans lines in
    /// its head, a comment is in the loop, or anything but blank space is between them.
    fn search_loop(&self, at: usize, ret: &V2Stmt) -> Option<SearchLoop> {
        let (head, open, close) = self.head_test(at)?;
        // `if test {`: the first statement of the body.
        let if_at = open + 1;
        if !matches!(&self.tokens.get(if_at).map(|t| &t.kind), Some(K::Ident(w)) if w == "if") {
            return None;
        }
        let (test, if_open, _) = self.head_test(if_at)?;
        if head.contains('\n') || test.contains('\n') {
            return None;
        }
        // The return after the loop: `return b;` up to its `;`, or the tail `b`.
        let r = self.token_at(stmt_span(ret))?;
        let (tail, end_tok) = match &self.tokens[r].kind {
            K::Ident(w) if w == "return" => match self.tokens.get(r + 2).map(|t| &t.kind) {
                Some(K::Semicolon) => (false, r + 2),
                _ => return None,
            },
            K::Ident(w) if w == "true" || w == "false" => (true, r),
            _ => return None,
        };
        let loop_open = self.offset(self.tokens[open].span)?;
        let loop_close = self.offset(self.tokens[close].span)?;
        let ret_at = self.offset(self.tokens[r].span)?;
        let end = self.offset(self.tokens[end_tok].span)?
            + match &self.tokens[end_tok].kind {
                K::Ident(w) => w.len(),
                _ => 1,
            };
        let src = self.source;
        if src[loop_open..loop_close].contains("//")
            || src[loop_open..loop_close].contains("/*")
            || !src.get(loop_close + 1..ret_at)?.trim().is_empty()
        {
            return None;
        }
        let test_from = self.offset(self.tokens.get(if_at + 1)?.span)?;
        let test_to = self.offset(self.tokens[if_open].span)?;
        Some(SearchLoop {
            head,
            test: test_from..test_to,
            if_tokens: (if_at, if_open),
            tail,
            end,
        })
    }

    /// Proposes `manual_any` for the loop at `span`: `from..found.end` becomes `search` (a
    /// tail) or `return search;`.
    fn propose_any(
        &mut self,
        span: Span,
        from: usize,
        found: &SearchLoop,
        (hit, after): (bool, bool),
        search: String,
    ) {
        let replacement = if found.tail {
            search.clone()
        } else {
            format!("return {search};")
        };
        let saved = (self.stmt, self.stmt_flows, self.secondary);
        (self.stmt, self.stmt_flows, self.secondary) = (Some(span), false, false);
        self.propose(
            MANUAL_ANY,
            span,
            format!(
                "this loop returns `{hit}` as soon as an object passes its test, and `{after}` after it"
            ),
            format!("write `{replacement}`; it builds the same nodes"),
            search,
            vec![TextEdit {
                start: from,
                end: found.end,
                replacement,
            }],
            None,
        );
        (self.stmt, self.stmt_flows, self.secondary) = saved;
    }
}
