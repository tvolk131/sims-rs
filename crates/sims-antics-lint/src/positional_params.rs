//! `prefer_positional_param`: a tree's `#[param(N)] let x: T;` bindings instead of the
//! positional parameters `x: T` they are.

use super::*;
use sims_antics::v2::ast::{AbiParamSlot, TreeMemberDecl};
use sims_antics::v2::lexer::TokenKind as K;
use sims_antics::v2::temp_args::CALL_WITH_TEMPS;

impl FileLinter<'_> {
    /// `prefer_positional_param`: a `#[bhav] fn` with no parameters of its own (a `sim: Sim`
    /// aside) whose body's top level binds argument words by `#[param(N)] let [mut] x: T;`,
    /// written with those words as its positional parameters: `fn f(&self, [mut] x: T)`, a
    /// word between two bound ones as `_: i16`. Both name the frame's `param[N]` (a `mut` one
    /// may be assigned), so the tree builds the same nodes; its callers in the file, which
    /// call it with no arguments (`f()` or a Sim tree's `f(sim)`, the call that passes the
    /// caller's temps), now say so (`f(temps)`, `f(sim, temps)`), and an `args = N` pin the
    /// parameters now declare is dropped. Its input, `#[param(N)] let`, is the lifter's own
    /// form, so the rule runs under the lifter's guard alone, where `f(temps)` is its
    /// intermediate pass-through too: the lift's last pass writes each as the typed call or
    /// `call_with_temps!` (v3.2 Wave 6G-3), and no user's file is offered `temps`.
    /// Reported only where the rewrite builds the same bytes (the rewrite is the fix).
    ///
    /// A tree with a `#[param]` binding below its top level, two of one word, or a pin of
    /// fewer words than it binds is left alone, as is one whose bindings or calls do not sit
    /// as the formatter writes them (each binding a line of its own).
    pub(super) fn prefer_positional_param(&mut self, t: &TreeMemberDecl) {
        // A tree whose parameters are `#[temp(0)] a, #[temp(1)] b, ..` in order: each arrives
        // in the temp its call stages, which is also the argument word `call(temps)` passes.
        // Each may become the positional parameter of its word where the body reads only the
        // word (its callers stage the same temps).
        let temp_params = t
            .params
            .iter()
            .enumerate()
            .all(|(i, p)| p.slot == AbiParamSlot::Temp(i as u8) && p.ty == V2Type::I16);
        if !temp_params {
            return;
        }
        // (index, statement) of each top-level binding.
        let mut bound: BTreeMap<u8, &V2Stmt> = BTreeMap::new();
        for s in &t.body {
            if let V2Stmt::LetUninit { param: Some(n), .. } = s
                && bound.insert(*n, s).is_some()
            {
                return;
            }
        }
        if bound.is_empty() {
            return;
        }
        let mut nested = false;
        for s in &t.body {
            if !matches!(s, V2Stmt::LetUninit { param: Some(_), .. }) {
                walk_stmts(std::slice::from_ref(s), &mut |x| {
                    nested |= matches!(x, V2Stmt::LetUninit { param: Some(_), .. });
                });
            }
        }
        let Some(&last) = bound.keys().next_back() else {
            return;
        };
        let staged = t.params.len();
        if staged > 0 && usize::from(last) >= staged {
            return;
        }
        let words = (usize::from(last) + 1).max(staged);
        let pinned = t.frame.as_ref().and_then(|f| f.args).map(usize::from);
        if nested || pinned.is_some_and(|a| a < words) {
            return;
        }
        let mut edits: Vec<TextEdit> = Vec::new();
        // Each binding's line goes, and its `[mut] x: T` becomes its word's parameter.
        let mut params: Vec<String> = vec!["_: i16".to_owned(); words];
        // A staged parameter no binding names keeps its name as the word's.
        for (i, p) in t.params.iter().enumerate() {
            params[i] = format!("{}{}: i16", if p.is_mut { "mut " } else { "" }, p.name);
        }
        for (&n, s) in &bound {
            let Some(at) = self.stmt_start(s) else {
                return;
            };
            let line_start = self.source[..at].rfind('\n').map_or(0, |k| k + 1);
            let Some(line_len) = self.source[at..].find('\n') else {
                return;
            };
            let line = &self.source[at..at + line_len];
            if self.source[line_start..at].trim() != "" {
                return;
            }
            let Some(decl) = line
                .trim_end()
                .strip_prefix(&format!("#[param({n})] let "))
                .and_then(|d| d.strip_suffix(';'))
            else {
                return;
            };
            params[usize::from(n)] = decl.to_owned();
            edits.push(TextEdit {
                start: line_start,
                end: at + line_len + 1,
                replacement: String::new(),
            });
        }
        // The signature: `fn name(` .. `)`, after a receiver or `sim: Sim` if any.
        let Some(from) = self.token_at(t.span) else {
            return;
        };
        let Some(fn_at) = (from..self.tokens.len())
            .take(64)
            .find(|&k| matches!(&self.tokens[k].kind, K::Ident(w) if w == "fn"))
        else {
            return;
        };
        let open = fn_at + 2;
        if !matches!(self.tokens.get(open).map(|tk| &tk.kind), Some(K::LParen)) {
            return;
        }
        // The signature's `)`, past any attribute's own parentheses.
        let Some(close) = syntax::group_close(self.tokens, open, &K::LParen, &K::RParen) else {
            return;
        };
        let Some(close_at) = self.offset(self.tokens[close].span) else {
            return;
        };
        let list = params.join(", ");
        if staged > 0 {
            // Each `#[temp(i)] name: T` becomes word i's parameter, in place.
            for (i, p) in params.iter().enumerate() {
                let attr = format!("#[temp({i})]");
                let Some(open_at) = self.offset(self.tokens[open].span) else {
                    return;
                };
                let sig = &self.source[open_at..close_at];
                let Some(at) = sig.find(&attr).map(|k| open_at + k) else {
                    return;
                };
                let mut depth = 0usize;
                let end = self.source[at..close_at]
                    .char_indices()
                    .find(|&(_, c)| match c {
                        '(' | '[' | '<' => {
                            depth += 1;
                            false
                        }
                        ')' | ']' | '>' => {
                            depth = depth.saturating_sub(1);
                            false
                        }
                        ',' => depth == 0,
                        _ => false,
                    })
                    .map_or(close_at, |(k, _)| at + k);
                edits.push(TextEdit {
                    start: at,
                    end,
                    replacement: p.clone(),
                });
            }
        } else {
            edits.push(TextEdit {
                start: close_at,
                end: close_at,
                replacement: if close == open + 1 {
                    list.clone()
                } else {
                    format!(", {list}")
                },
            });
        }
        // `args = N` where the parameters now declare it.
        if pinned == Some(words) {
            let Some(fn_off) = self.offset(self.tokens[fn_at].span) else {
                return;
            };
            let head = &self.source[..fn_off];
            let Some(attr) = head.rfind("#[bhav(") else {
                return;
            };
            let pin = format!("args = {words}");
            let Some(k) = head[attr..].find(&pin).map(|k| attr + k) else {
                return;
            };
            let (start, end) = if head[..k].ends_with(", ") {
                (k - 2, k + pin.len())
            } else if head[k + pin.len()..].starts_with(", ") {
                (k, k + pin.len() + 2)
            } else {
                return;
            };
            edits.push(TextEdit {
                start,
                end,
                replacement: String::new(),
            });
        }
        // The object's calls with no arguments (a Sim tree's: none after its Sim) pass the
        // caller's temps: `self.f()` or a bare `f()` inside the braces around the tree (another
        // object's tree of that name is another tree).
        let sim = t.sim_binding.is_some();
        let Some(blocks) = self.object_blocks(from) else {
            return;
        };
        // A tree that took staged parameters is called with them still.
        let calls: Vec<usize> = if staged > 0 {
            Vec::new()
        } else {
            blocks
                .iter()
                .flat_map(|&(first, last)| first + 1..last.saturating_sub(2))
                .collect()
        };
        for k in calls {
            if !matches!(&self.tokens[k].kind, K::Ident(w) if *w == t.ident)
                || self.tokens[k + 1].kind != K::LParen
                || matches!(&self.tokens[k - 1].kind, K::Ident(w) if w == "fn")
            {
                continue;
            }
            // A method call names its receiver (`self`, the cursor, a handle): the tree runs
            // on it, with the caller's temps all the same.
            if self.tokens[k - 1].kind == K::Dot && !matches!(&self.tokens[k - 2].kind, K::Ident(_))
            {
                continue;
            }
            // `call_with_temps!(self.f(..))` passes the caller's temps already.
            if self.in_call_with_temps(k) {
                continue;
            }
            let (close, pass) = if sim {
                (k + 3, ", temps")
            } else {
                (k + 2, "temps")
            };
            let shape = self
                .tokens
                .get(close)
                .is_some_and(|tk| tk.kind == K::RParen)
                && (!sim || matches!(self.tokens[k + 2].kind, K::Ident(_)));
            if !shape {
                continue;
            }
            let Some(at) = self.offset(self.tokens[close].span) else {
                return;
            };
            edits.push(TextEdit {
                start: at,
                end: at,
                replacement: pass.to_owned(),
            });
        }
        let head = format!("fn {}({list})", t.ident);
        let saved = self.stmt.take();
        self.propose(
            PREFER_POSITIONAL_PARAM,
            t.span,
            format!(
                "{} `#[param(N)] let` binding(s) name this tree's argument words",
                bound.len()
            ),
            format!(
                "declare them as its parameters: `{head}`, and pass `temps` where it is called with no arguments of its own"
            ),
            head,
            edits,
            None,
        );
        self.stmt = saved;
    }

    /// The token indices of the `{` and `}` of each block of the object or trait whose member
    /// token `at` is in: the block around it and, in an `impl` of a type, every other
    /// top-level `impl` of that type (`impl Object for X` holds the hooks, `impl X` the trees).
    pub(super) fn object_blocks(&self, at: usize) -> Option<Vec<(usize, usize)>> {
        let around = self.enclosing_braces(at)?;
        let mut out = vec![around];
        let Some(K::Ident(ty)) = around.0.checked_sub(1).map(|k| &self.tokens[k].kind) else {
            return Some(out);
        };
        let mut depth = 0usize;
        let mut impl_at: Option<usize> = None;
        for (k, t) in self.tokens.iter().enumerate() {
            match &t.kind {
                K::Ident(w) if depth == 0 && w == "impl" => impl_at = Some(k),
                K::LBrace => {
                    if depth == 0
                        && impl_at.take().is_some()
                        && k != around.0
                        && matches!(&self.tokens[k - 1].kind, K::Ident(n) if n == ty)
                    {
                        out.push((k, self.closing_brace(k)?));
                    }
                    depth += 1;
                }
                K::RBrace => depth = depth.saturating_sub(1),
                K::Semicolon if depth == 0 => impl_at = None,
                _ => {}
            }
        }
        if out.len() > 1 && !self.is_impl_block(around.0) {
            out.truncate(1);
        }
        Some(out)
    }

    /// Whether the call whose name is token `at` is the one `call_with_temps!(..)` wraps: its
    /// path (`self.f`, `f`, `m::f`) opens right after `call_with_temps ! (`, past any more
    /// `(` (`call_with_temps!((self.f()))`).
    fn in_call_with_temps(&self, at: usize) -> bool {
        let mut k = at;
        while k >= 2
            && matches!(self.tokens[k - 1].kind, K::Dot | K::ColonColon)
            && matches!(self.tokens[k - 2].kind, K::Ident(_))
        {
            k -= 2;
        }
        if k == 0 || self.tokens[k - 1].kind != K::LParen {
            return false;
        }
        while k >= 1 && self.tokens[k - 1].kind == K::LParen {
            k -= 1;
        }
        k >= 2
            && self.tokens[k - 1].kind == K::Bang
            && matches!(&self.tokens[k - 2].kind, K::Ident(w) if w == CALL_WITH_TEMPS)
    }

    /// Whether the top-level `{` at `open` opens an `impl` block.
    fn is_impl_block(&self, open: usize) -> bool {
        (0..open)
            .rev()
            .take_while(|&k| !matches!(self.tokens[k].kind, K::RBrace | K::Semicolon))
            .any(|k| matches!(&self.tokens[k].kind, K::Ident(w) if w == "impl"))
    }

    /// The token indices of the `{` and `}` around token `at` (an object's or template's
    /// body, for a member).
    fn enclosing_braces(&self, at: usize) -> Option<(usize, usize)> {
        let mut depth = 0usize;
        let open = (0..at).rev().find(|&k| match self.tokens[k].kind {
            K::RBrace => {
                depth += 1;
                false
            }
            K::LBrace if depth == 0 => true,
            K::LBrace => {
                depth -= 1;
                false
            }
            _ => false,
        })?;
        Some((open, self.closing_brace(open)?))
    }
}
