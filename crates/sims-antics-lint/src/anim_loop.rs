//! `manual_anim_loop`: an animation's step loop `while !Anim::..step(&mut ev) { .. }` with a
//! local of its own, instead of `for event in Anim::.. { .. }`.

use super::anim_events::anim_event_uses;
use super::*;
use sims_antics::v2::lexer::TokenKind as K;

/// The binding a rewritten loop names its events by, where nothing else in the loop does.
const EVENT_BINDING: &str = "event";

/// The `Anim` chain of `!CHAIN.step(&mut name)` (`name` is `None` for `!CHAIN.step()`): the
/// test of an animation's step loop.
fn anim_step_test<'e>(
    cond: &'e V2Expr,
) -> Option<(sims_antics::v2::lower::BuilderChain<'e>, Option<&'e str>)> {
    let V2Expr::Unary {
        op: V2UnaryOp::Not,
        inner,
        ..
    } = cond
    else {
        return None;
    };
    let chain = sims_antics::v2::lower::extract_builder_chain(inner)?;
    if chain.noun != "Anim" || chain.terminal != "step" || !chain.terminal_type_args.is_empty() {
        return None;
    }
    if chain
        .modifiers
        .iter()
        .any(|(m, ..)| matches!(*m, "step" | "play"))
    {
        return None;
    }
    match chain.terminal_args {
        [] => Some((chain, None)),
        [arg] => match &arg.value {
            V2Expr::MutRef { inner, .. } => match inner.as_ref() {
                V2Expr::Ident(_, n) => Some((chain, Some(n.as_str()))),
                _ => None,
            },
            _ => None,
        },
        _ => None,
    }
}

impl FileLinter<'_> {
    /// `manual_anim_loop`: `let [mut] v: i16;` whose only uses are one animation's step loop
    /// `while !Anim::..step(&mut v) { .. }` (its test, and reads in its body), written as the
    /// loop over the animation's events `for event in Anim::.. { .. }`: the binding is the
    /// loop's own local, so the `let` goes (`v` keeps its name where the loop names `event`
    /// otherwise). Reported only where the rewrite builds the same bytes (the rewrite is the
    /// fix): the loop's local is declared where the loop is, so it is kept where that holds
    /// its frame word.
    ///
    /// A `#[slot(N)]` binding, one a raw block or a `$Local:N` string token reads, one the
    /// loop's body writes (or lends as `&mut`), and one two loops share are left alone.
    pub(super) fn manual_anim_loop(&mut self, list: &[V2Stmt], i: usize) {
        match &list[i] {
            V2Stmt::LetUninit {
                name,
                ty: V2Type::I16,
                slot: None,
                param: None,
                ..
            } => self.anim_loop_with_local(list, i, name),
            s @ V2Stmt::While { cond, .. } => {
                // `while !Anim::..ignore_events().step() { .. }` (or `.event_local(n)`): the
                // events go where the chain says, so the loop binds none.
                if let Some((chain, None)) = anim_step_test(cond)
                    && chain
                        .modifiers
                        .iter()
                        .any(|(m, ..)| matches!(*m, "ignore_events" | "event_local"))
                {
                    self.propose_anim_loop(s, None, "_");
                }
            }
            _ => {}
        }
    }

    fn anim_loop_with_local(&mut self, list: &[V2Stmt], i: usize, name: &str) {
        if self.read_by_string_token(name) {
            return;
        }
        let rest = &list[i + 1..];
        let Some((all, _)) = anim_event_uses(rest, name) else {
            return;
        };
        let mut loops: Vec<&V2Stmt> = Vec::new();
        walk_stmts(rest, &mut |s| {
            if let V2Stmt::While { cond, .. } = s
                && let Some((_, Some(n))) = anim_step_test(cond)
                && n == name
            {
                loops.push(s);
            }
        });
        let [s] = loops.as_slice() else {
            return;
        };
        let V2Stmt::While { body, .. } = s else {
            return;
        };
        let Some((in_loop, _)) = anim_event_uses(std::slice::from_ref(*s), name) else {
            return;
        };
        if in_loop != all || sims_antics::v2::lower::stmts_mutate_or_borrow_ident(body, name) {
            return;
        }
        let Some(start) = self.stmt_line_start(&list[i]) else {
            return;
        };
        // The `let` and its line: nothing else may share it.
        let Some(semi) = self.source[start..].find(';').map(|n| start + n) else {
            return;
        };
        let line_end = self.source[semi..]
            .find('\n')
            .map_or(self.source.len(), |n| semi + n + 1);
        if !self.source[semi + 1..line_end].trim().is_empty() {
            return;
        }
        let drop_let = TextEdit {
            start,
            end: line_end,
            replacement: String::new(),
        };
        self.propose_anim_loop(s, Some(drop_let), name);
    }

    /// Proposes `s` (an animation's step loop storing its events in `name`, or `_`) as the
    /// loop over its events, with `drop_let` (the binding's `let`) if any.
    fn propose_anim_loop(&mut self, s: &V2Stmt, drop_let: Option<TextEdit>, name: &str) {
        let V2Stmt::While {
            span,
            cancel_on_abort: false,
            ..
        } = s
        else {
            return;
        };
        let Some(at) = self.token_at(*span) else {
            return;
        };
        if !matches!(&self.tokens[at].kind, K::Ident(w) if w == "while") {
            return;
        }
        let Some((test, open, close)) = self.head_test(at) else {
            return;
        };
        let Some(chain) = test.strip_prefix('!') else {
            return;
        };
        let tail = if name == "_" {
            ".step()".to_owned()
        } else {
            format!(".step(&mut {name})")
        };
        let Some(chain) = chain.trim_start().strip_suffix(&tail) else {
            return;
        };
        if chain.contains('\n') {
            return;
        }
        // The loop's binding: `event`, where neither its test nor its body names that.
        let named = |w: &str| {
            (at..close).any(|k| matches!(&self.tokens[k].kind, K::Ident(x) if x == w))
                || (at..close).any(|k| matches!(&self.tokens[k].kind, K::RawBlock(_)))
        };
        let binding = if name != "_" && !named(EVENT_BINDING) {
            EVENT_BINDING
        } else {
            name
        };
        let (Some(from), Some(brace)) = (
            self.offset(self.tokens[at].span),
            self.offset(self.tokens[open].span),
        ) else {
            return;
        };
        let mut edits: Vec<TextEdit> = drop_let.into_iter().collect();
        edits.push(TextEdit {
            start: from,
            end: brace,
            replacement: format!("for {binding} in {chain} "),
        });
        if binding != name {
            for k in open + 1..close {
                if matches!(&self.tokens[k].kind, K::Ident(x) if x == name)
                    && self.tokens[k - 1].kind != K::Dot
                {
                    let Some(w) = self.offset(self.tokens[k].span) else {
                        return;
                    };
                    edits.push(TextEdit {
                        start: w,
                        end: w + name.len(),
                        replacement: binding.to_owned(),
                    });
                }
            }
        }
        let head = format!("for {binding} in {chain}");
        let saved = (self.stmt, self.stmt_flows, self.secondary);
        (self.stmt, self.stmt_flows, self.secondary) = (Some(*span), false, false);
        self.propose(
            MANUAL_ANIM_LOOP,
            *span,
            "this loop steps an animation and reads its events in a local of its own".to_owned(),
            format!("write `{head} {{ .. }}`; it builds the same nodes"),
            head,
            edits,
            None,
        );
        (self.stmt, self.stmt_flows, self.secondary) = saved;
    }
}
