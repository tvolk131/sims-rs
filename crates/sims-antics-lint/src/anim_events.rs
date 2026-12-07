//! `unread_anim_event`: a local that only an `Anim` writes its events to
//! (`let ev: i16; .. Anim::new(4).play(&mut ev);`), which `.ignore_events()` says with no local.

use super::*;

/// The `Anim` terminals that take the event local `&mut v` as their only argument.
const EVENT_TERMINALS: [&str; 2] = ["play", "step"];

/// How `rest` (the statements after a `let`) names `name`: how many times in all, and the
/// `&mut name` arguments of `Anim` `.play()` / `.step()` among them (with their spans). A
/// closure's body is walked too; `None` when a raw block names it or addresses `local[N]`.
pub(super) fn anim_event_uses(rest: &[V2Stmt], name: &str) -> Option<(usize, Vec<Span>)> {
    let mut all = 0usize;
    let mut events = Vec::new();
    let mut raw = false;
    fn exprs<'a>(e: &'a V2Expr, f: &mut dyn FnMut(&'a V2Expr), closures: &mut Vec<&'a [V2Stmt]>) {
        walk_expr(e, &mut |x| {
            if let V2Expr::Closure { body, .. } = x {
                closures.push(body.as_slice());
            }
            f(x);
        });
    }
    let mut lists: Vec<&[V2Stmt]> = vec![rest];
    while let Some(list) = lists.pop() {
        let mut closures: Vec<&[V2Stmt]> = Vec::new();
        walk_stmts(list, &mut |s| {
            if let V2Stmt::RawAir { code, .. } = s {
                raw |= raw_names(code, name) || raw_indexes(code, "local");
            }
            for e in stmt_exprs(s) {
                exprs(
                    e,
                    &mut |x| {
                        if is_ident(x, name) {
                            all += 1;
                        }
                        if let Some(chain) = sims_antics::v2::lower::extract_builder_chain(x)
                            && chain.noun == "Anim"
                            && EVENT_TERMINALS.contains(&chain.terminal)
                            && !chain
                                .modifiers
                                .iter()
                                .any(|(m, ..)| matches!(*m, "event_local" | "ignore_events"))
                            && let [arg] = chain.terminal_args
                            && let V2Expr::MutRef { inner, .. } = &arg.value
                            && is_ident(inner, name)
                        {
                            events.push(arg.span);
                        }
                    },
                    &mut closures,
                );
            }
        });
        lists.extend(closures);
    }
    (!raw).then_some((all, events))
}

impl FileLinter<'_> {
    /// `unread_anim_event`: `let v: i16;` (or `#[slot(N)] let v: i16;`) whose only uses are
    /// `Anim` event outputs (`.play(&mut v)`, `.step(&mut v)`): nothing reads the events, so
    /// `.ignore_events().play()` drops the local. Proposed, and kept when the file builds to
    /// the same bytes (the events' word moves after every other local, which a build shows).
    pub(super) fn unread_anim_event(&mut self, list: &[V2Stmt], i: usize) {
        let V2Stmt::LetUninit {
            span,
            name,
            ty: V2Type::I16,
            param: None,
            ..
        } = &list[i]
        else {
            return;
        };
        if name.starts_with('_') || self.read_by_string_token(name) {
            return;
        }
        let Some((all, events)) = anim_event_uses(&list[i + 1..], name) else {
            return;
        };
        if events.is_empty() || all != events.len() {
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
        let mut fixes = vec![TextEdit {
            start,
            end: line_end,
            replacement: String::new(),
        }];
        for at in events {
            // `play(&mut v)` as written, with nothing else in the parentheses.
            let Some(arg) = self.offset(at) else {
                return;
            };
            let src = self.source;
            let Some(open) = src[..arg].trim_end().strip_suffix('(').map(str::len) else {
                return;
            };
            let head = &src[..open];
            let Some(terminal) = EVENT_TERMINALS.iter().find(|t| head.ends_with(**t)) else {
                return;
            };
            let after = src[arg..].strip_prefix("&mut").map(str::trim_start);
            let Some(rest) = after.and_then(|r| r.strip_prefix(name.as_str())) else {
                return;
            };
            let close = rest.len() - rest.trim_start().len();
            if !rest[close..].starts_with(')') {
                return;
            }
            let end = src.len() - rest.len() + close + 1;
            fixes.push(TextEdit {
                start: open - terminal.len(),
                end,
                replacement: format!("ignore_events().{terminal}()"),
            });
        }
        self.propose(
            UNREAD_ANIM_EVENT,
            *span,
            format!("nothing reads the events the animation stores in `{name}`"),
            format!(
                "drop `{name}` and write `.ignore_events().play()` (or `.step()`); it builds the same nodes"
            ),
            ".ignore_events()".to_owned(),
            fixes,
            None,
        );
    }

    /// Where the line of `stmt` starts, when only indentation and its attributes come before
    /// it there.
    pub(super) fn stmt_line_start(&self, stmt: &V2Stmt) -> Option<usize> {
        let from = self.offset(stmt_span(stmt))?;
        let line_start = self.source[..from].rfind('\n').map_or(0, |n| n + 1);
        let prefix = self.source[line_start..from].trim();
        (prefix.is_empty() || (prefix.starts_with("#[") && prefix.ends_with(']')))
            .then_some(line_start)
    }
}
