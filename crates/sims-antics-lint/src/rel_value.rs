//! `prefer_rel_value` (v3.3 Wave 7C-2): a `Rel` read written through an out-parameter where its
//! value form names the read:
//!
//! - `Rel::..().get(&mut x);` is `x = Rel::..().get();` (a `let x: i16;` right before it then
//!   folds onto it, `separate_let_init`);
//! - `let x: i16; Rel::..().try_get(&mut x)?;` is `let x = Rel::..().try_get()?;`;
//! - `let x: i16; if !Rel::..().try_get(&mut x) { <leaves> }` is
//!   `let Some(x) = Rel::..().try_get() else { <leaves> };`;
//! - `let x: i16; if Rel::..().try_get(&mut x) { A } else { B }`, where nothing after the `if`
//!   names `x`, is `if let Some(x) = Rel::..().try_get() { A } else { B }`.
//!
//! The compiler lowers each value form as the out-parameter statement it stands for (v3.3
//! Wave 7B-1), but an object whose trees stage copies (the compiler's `copy_staging`) keeps
//! a scratch local for the read, so every rewrite is proposed (as a secondary finding) and
//! kept only where the file builds the same bytes. `Rel::legacy()` writes a parameter word and keeps its out-parameter.

use super::*;
use sims_antics::v2::lexer::TokenKind as K;

/// The `Rel` value forms' terminals.
const GET: &str = "get";
const TRY_GET: &str = "try_get";

impl FileLinter<'_> {
    /// Whether `e` is a `Rel` builder chain this file does not shadow, outside `Rel::legacy()`:
    /// `Rel::<ctor>(..)` then zero or more method calls (none `legacy`).
    fn is_rel_chain(&self, e: &V2Expr) -> bool {
        match e {
            V2Expr::MethodCall {
                receiver, method, ..
            } => method != "legacy" && self.is_rel_chain(receiver),
            V2Expr::Call { callee, .. } => matches!(callee.as_ref(),
                V2Expr::Path(_, parts) if matches!(parts.as_slice(), [noun, ctor] if noun == "Rel" && ctor != "legacy")),
            _ => false,
        }
    }

    /// For `<chain>.<terminal>(&mut x)` with `terminal` one of [`GET`] / [`TRY_GET`]: the
    /// binding `x`, and the byte offsets of the chain's start, the terminal's `(` and one past
    /// its `)`. `None` unless the out-argument is `&mut` of a plain name the chain itself does
    /// not read, and the text holds `&mut x` alone between the parentheses.
    fn rel_out_read(&self, e: &V2Expr, terminal: &str) -> Option<(String, usize, usize, usize)> {
        let V2Expr::MethodCall {
            span: dot,
            receiver,
            method,
            type_args,
            args,
        } = e
        else {
            return None;
        };
        if method != terminal || !type_args.is_empty() || !self.is_rel_chain(receiver) {
            return None;
        }
        let [arg] = args.as_slice() else {
            return None;
        };
        let V2Expr::MutRef { inner, .. } = &arg.value else {
            return None;
        };
        let V2Expr::Ident(_, name) = inner.as_ref() else {
            return None;
        };
        if self.bound.contains("Rel")
            || self.symbols.user_defined("Rel")
            || mentions_ident(receiver, name).is_some()
            || name == "Rel"
            || !self.tree.as_ref().is_some_and(|t| t.lets.contains(name))
        {
            return None;
        }
        let src = self.source;
        let start = self.offset(expr_start(receiver))?;
        let dot = self.offset(*dot)?;
        let open = dot + src.get(dot..)?.find('(')?;
        let close = group_end(src, open)?;
        // The chain's text from its first token: a grouped receiver (`(Rel::..())`) starts
        // before `Rel`, and its text then holds a `)` it does not open. Such a chain keeps
        // its out-parameter.
        let chain = src.get(start..open)?;
        if chain.matches('(').count() != chain.matches(')').count() {
            return None;
        }
        // `( &mut x )` and nothing else: a comment or another spelling keeps its text.
        let inside = src.get(open + 1..close - 1)?.trim();
        let place = inside.strip_prefix('&')?.trim_start().strip_prefix("mut")?;
        if !place.starts_with(char::is_whitespace) || place.trim() != name {
            return None;
        }
        Some((name.clone(), start, open, close))
    }

    /// The `let [mut] x: i16;` at `list[i]` a value form may bind, as its name, whether it is
    /// `mut`, and its source range (from `let` through `;`): unpinned (a `let Some` binding has
    /// no slot), no parameter or temp binding, typed `i16`.
    fn rel_value_decl(&self, list: &[V2Stmt], i: usize) -> Option<(String, bool, usize, usize)> {
        let V2Stmt::LetUninit {
            span,
            name,
            ty: V2Type::I16,
            slot: None,
            param: None,
            temp: None,
            is_mut,
        } = list.get(i)?
        else {
            return None;
        };
        let at = self.token_at(*span)?;
        let toks = self.tokens;
        if !matches!(&toks.get(at)?.kind, K::Ident(w) if w == "let") {
            return None;
        }
        let semi = toks[at..].iter().position(|t| t.kind == K::Semicolon)? + at;
        let start = self.offset(toks[at].span)?;
        let end = self.offset(toks[semi].span)? + 1;
        Some((name.clone(), *is_mut, start, end))
    }

    /// [`Self::propose`] as a secondary finding: its builds come after every other finding's
    /// (see `trials.rs`). Many value forms build other bytes (the compiler keeps a scratch copy
    /// of the read in some objects), and their refused trials would otherwise take builds
    /// another rule's finding needs, leaving that finding untried and the lift's gated counts
    /// changed.
    fn propose_rel(
        &mut self,
        at: Span,
        message: String,
        help: String,
        suggestion: String,
        fixes: Vec<TextEdit>,
    ) {
        let saved = std::mem::replace(&mut self.secondary, true);
        self.propose(PREFER_REL_VALUE, at, message, help, suggestion, fixes, None);
        self.secondary = saved;
    }

    /// `prefer_rel_value` at `list[i]`: see the module docs.
    pub(super) fn prefer_rel_value(&mut self, list: &[V2Stmt], i: usize) {
        if self.unbuilt {
            return;
        }
        // `Rel::..().get(&mut x);`, `x` a `let` of the tree not bound to a temp or a parameter
        // word by an earlier declaration of this list.
        if let V2Stmt::Expr { span, expr } = &list[i]
            && let Some((name, start, open, close)) = self.rel_out_read(expr, GET)
        {
            let pinned = list[..i].iter().any(|s| {
                matches!(s, V2Stmt::LetUninit { name: n, temp, param, .. }
                    if *n == name && (temp.is_some() || param.is_some()))
            });
            let src = self.source;
            if pinned
                || src
                    .get(skip_ws(src, close)..)
                    .is_none_or(|r| !r.starts_with(';'))
            {
                return;
            }
            let end = skip_ws(src, close) + 1;
            let text = format!("{name} = {}();", &src[start..open]);
            self.propose_rel(
                *span,
                format!("`Rel::..().get(&mut {name})`: the read is the value of `.get()`"),
                format!("write `{text}`; it builds the same Relationship node"),
                text.clone(),
                vec![TextEdit {
                    start,
                    end,
                    replacement: text,
                }],
            );
            return;
        }
        let Some((name, is_mut, decl_start, decl_end)) = self.rel_value_decl(list, i) else {
            return;
        };
        let src = self.source;
        let span = stmt_span(&list[i]);
        let (fixes, text, help) = match list.get(i + 1) {
            // `let x: i16; Rel::..().try_get(&mut x)?;`
            Some(V2Stmt::Expr {
                expr:
                    V2Expr::Try {
                        inner,
                        assert: false,
                        ..
                    },
                ..
            }) => {
                let Some((n, start, open, close)) = self.rel_out_read(inner, TRY_GET) else {
                    return;
                };
                let q = skip_ws(src, close);
                if n != name
                    || !src[q..].starts_with('?')
                    || !src[skip_ws(src, q + 1)..].starts_with(';')
                {
                    return;
                }
                let end = skip_ws(src, q + 1) + 1;
                let mutable = if is_mut { "mut " } else { "" };
                let text = format!("let {mutable}{name} = {}()?;", &src[start..open]);
                let fixes = vec![TextEdit {
                    start: decl_start,
                    end,
                    replacement: text.clone(),
                }];
                (fixes, text, format!("`{name}` is the read, or `?` leaves"))
            }
            Some(V2Stmt::If {
                span,
                cond,
                then_body,
                else_body,
            }) => {
                let (call, negated) = match cond {
                    V2Expr::Unary {
                        op: V2UnaryOp::Not,
                        inner,
                        ..
                    } => (inner.as_ref(), true),
                    c => (c, false),
                };
                let Some((n, start, open, close)) = self.rel_out_read(call, TRY_GET) else {
                    return;
                };
                let Some(if_at) = self.offset(*span) else {
                    return;
                };
                let brace = skip_ws(src, close);
                // `if [!]<call> {`, not an `else if` (the `let` sits right before it).
                let head = src.get(if_at..start).unwrap_or_default();
                let want = if negated { "!" } else { "" };
                let head_ok = head
                    .strip_prefix("if")
                    .is_some_and(|h| h.starts_with(char::is_whitespace) && h.trim() == want);
                // A `Some(x)` binding is not `mut`: a `let mut x` the block writes keeps its
                // out-parameter.
                if n != name
                    || is_mut
                    || !head_ok
                    || !src[brace..].starts_with('{')
                    || src
                        .get(decl_end..if_at)
                        .is_none_or(|g| !g.trim().is_empty())
                {
                    return;
                }
                let chain = &src[start..open];
                if negated {
                    // `let .. else` takes a block that always leaves, naming no `x` (the
                    // binding is the read's, not an earlier `x`).
                    if !else_body.is_empty()
                        || !then_body.last().is_some_and(stmt_leaves)
                        || names_anywhere(then_body, &name)
                    {
                        return;
                    }
                    let Some(end) = self.block_end(brace) else {
                        return;
                    };
                    let fixes = vec![
                        TextEdit {
                            start: decl_start,
                            end: brace,
                            replacement: format!("let Some({name}) = {chain}() else "),
                        },
                        TextEdit {
                            start: end,
                            end,
                            replacement: ";".to_owned(),
                        },
                    ];
                    let text = format!("let Some({name}) = {chain}() else {{ .. }};");
                    (
                        fixes,
                        text,
                        format!("`{name}` is the read for the rest of the block"),
                    )
                } else {
                    // The binding ends with the `if`: nothing after it, nor the `else` arm,
                    // may name `x`.
                    if names_anywhere(&list[i + 2..], &name) || names_anywhere(else_body, &name) {
                        return;
                    }
                    let fixes = vec![TextEdit {
                        start: decl_start,
                        end: brace,
                        replacement: format!("if let Some({name}) = {chain}() "),
                    }];
                    let text = format!("if let Some({name}) = {chain}() {{ .. }}");
                    (fixes, text, format!("`{name}` is the read in the block"))
                }
            }
            _ => return,
        };
        self.propose_rel(
            span,
            format!("`let {name}: i16;` only holds a `Rel::..().try_get(&mut {name})` read"),
            format!("write `{text}`; {help}, and it builds the same Relationship node"),
            text,
            fixes,
        );
    }
}
